use std::num::NonZero;
use std::time::Duration;
use std::io::{BufReader, BufWriter, Write, Seek, SeekFrom};
use std::fs::File;
use rodio::{Source, Decoder};
use rubato::{Fft, FixedSync, Indexing, Resampler};
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;

use super::mod_types::DecodedSource;
use super::symphonia::SymphoniaSource;
use crossbeam::channel::unbounded;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::num::NonZero as NZ;

pub struct RubatoResampler {
    pub source:             DecodedSource,
    pub resampler:          Fft<f32>,
    pub input_buf:          Vec<Vec<f32>>,
    pub output_buf:         Vec<Vec<f32>>,
    pub output_interleaved: Vec<f32>,
    pub output_pos:         usize,
    pub chunk_size:         usize,
    pub channels:           usize,
    pub dst_rate:           NonZero<u32>,
    pub done:               bool,
}

impl RubatoResampler {
    pub fn new(source: DecodedSource, dst_rate: NonZero<u32>) -> Result<Self, String> {
        let src_rate = source.sample_rate();
        let channels = source.channels().get() as usize;

        let resampler = Fft::<f32>::new(
            src_rate.get() as usize,
            dst_rate.get() as usize,
            1024,
            1,
            channels,
            FixedSync::Both,
        )
        .map_err(|e| format!("Failed to create resampler: {}", e))?;

        let chunk_size        = resampler.input_frames_next();
        let output_frames_max = resampler.output_frames_max();

        Ok(Self {
            source,
            resampler,
            input_buf:          vec![vec![0.0f32; chunk_size]; channels],
            output_buf:         vec![vec![0.0f32; output_frames_max]; channels],
            output_interleaved: Vec::with_capacity(output_frames_max * channels),
            output_pos:         0,
            chunk_size,
            channels,
            dst_rate,
            done:               false,
        })
    }

    fn fill_input(&mut self) -> usize {
        for frame in 0..self.chunk_size {
            for ch in 0..self.channels {
                match self.source.next() {
                    Some(s) => self.input_buf[ch][frame] = s,
                    None => {
                        for pad_ch in ch..self.channels {
                            self.input_buf[pad_ch][frame] = 0.0;
                        }
                        for pad_frame in (frame + 1)..self.chunk_size {
                            for pad_ch in 0..self.channels {
                                self.input_buf[pad_ch][pad_frame] = 0.0;
                            }
                        }
                        return frame;
                    }
                }
            }
        }
        self.chunk_size
    }

    fn process_next_chunk(&mut self) -> bool {
        if self.done {
            return false;
        }

        let mut frames_read = self.fill_input();
        if self.source.take_seek_flushed() {
            self.output_interleaved.clear();
            self.output_pos = 0;
            self.resampler.reset();
            // Discard mixed pre/post-seek samples and refill cleanly from the seek target.
            frames_read = self.fill_input();
        }
        if frames_read == 0 {
            self.done = true;
            return false;
        }

        let is_last = frames_read < self.chunk_size;

        for ch in &mut self.output_buf {
            ch.fill(0.0);
        }

        let output_frames_max = self.resampler.output_frames_max();
        let input_adapter = SequentialSliceOfVecs::new(
            &self.input_buf, self.channels, self.chunk_size,
        ).map_err(|e| format!("Input adapter error: {}", e));
        let output_adapter = SequentialSliceOfVecs::new_mut(
            &mut self.output_buf, self.channels, output_frames_max,
        ).map_err(|e| format!("Output adapter error: {}", e));

        let result = match (input_adapter, output_adapter) {
            (Ok(inp), Ok(mut out)) => {
                let indexing = if is_last {
                    Some(Indexing {
                        input_offset: 0,
                        output_offset: 0,
                        active_channels_mask: None,
                        partial_len: Some(frames_read),
                    })
                } else {
                    None
                };
                self.resampler.process_into_buffer(&inp, &mut out, indexing.as_ref())
            }
            (Err(e), _) | (_, Err(e)) => {
                tracing::warn!("[AUDIO] Resampler adapter error: {}", e);
                self.done = true;
                return false;
            }
        };

        match result {
            Ok((_, out_frames)) => {
                self.output_interleaved.clear();
                for frame in 0..out_frames {
                    for ch in 0..self.channels {
                        self.output_interleaved.push(self.output_buf[ch][frame]);
                    }
                }
                self.output_pos = 0;
            }
            Err(e) => {
                tracing::warn!("[AUDIO] Resampler error: {}", e);
                self.done = true;
                return false;
            }
        }

        if frames_read < self.chunk_size {
            // Flush FFT resampler delay tail with a zero-padded chunk before marking done.
            let delay_frames = self.resampler.output_delay();
            if delay_frames > 0 {
                for ch in &mut self.input_buf {
                    ch.fill(0.0);
                }
                for ch in &mut self.output_buf {
                    ch.fill(0.0);
                }
                let output_frames_max = self.resampler.output_frames_max();
                if let (Ok(inp), Ok(mut out)) = (
                    SequentialSliceOfVecs::new(&self.input_buf, self.channels, self.chunk_size),
                    SequentialSliceOfVecs::new_mut(&mut self.output_buf, self.channels, output_frames_max),
                ) {
                    if let Ok((_, tail_frames)) = self.resampler.process_into_buffer(&inp, &mut out, None) {
                        let keep = tail_frames.min(delay_frames);
                        for frame in 0..keep {
                            for ch in 0..self.channels {
                                self.output_interleaved.push(self.output_buf[ch][frame]);
                            }
                        }
                    }
                }
            }
            self.done = true;
        }

        true
    }
}

impl Iterator for RubatoResampler {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.source.take_seek_flushed() {
            self.output_interleaved.clear();
            self.output_pos = 0;
            self.done = false;
            self.resampler.reset();
        }
        loop {
            if self.output_pos < self.output_interleaved.len() {
                let s = self.output_interleaved[self.output_pos];
                self.output_pos += 1;
                return Some(s);
            }
            if !self.process_next_chunk() {
                return None;
            }
        }
    }
}

impl Source for RubatoResampler {
    fn current_span_len(&self) -> Option<usize> {
        let remaining = self.output_interleaved.len().saturating_sub(self.output_pos);
        if remaining > 0 { Some(remaining) } else { None }
    }
    fn channels(&self) -> NonZero<u16> {
        NonZero::new(self.channels as u16).unwrap()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.dst_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Resample an audio file for preload, writing the resampled output to a temp file.
/// Returns the path to the resampled file.
pub fn resample_for_preload(
    input_path: &str,
    dst_sample_rate: u32,
    dst_channels: u16,
) -> Result<String, String> {
    // For preload, we need to open the file with all the SymphoniaSource parameters
    // We use dummy values for things not needed during preload (seek_rx, repeat_one_rx, etc.)
    use super::symphonia::SymphoniaSource;
    use super::mod_types::DecodedSource;
    use crossbeam::channel::unbounded;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::num::NonZero as NZ;
    
    // Create dummy channels for parameters not needed during preload
    let (seek_tx, seek_rx) = unbounded::<Duration>();
    let (repeat_one_tx, repeat_one_rx) = unbounded::<bool>();
    let (event_tx, _event_rx) = unbounded::<super::mod_types::AudioEvent>();
    let volume = Arc::new(std::sync::atomic::AtomicU32::new(1.0f32.to_bits()));
    let replay_gain_enabled = Arc::new(AtomicBool::new(true));
    let skip_silence_enabled = Arc::new(AtomicBool::new(false));
    let device_channels = NZ::new(dst_channels).unwrap_or(NZ::new(2).unwrap());
    
    let source = SymphoniaSource::open(
        input_path,
        None, // replay_gain_db
        seek_rx,
        repeat_one_rx,
        event_tx,
        0, // generation (dummy)
        volume,
        replay_gain_enabled,
        skip_silence_enabled,
        device_channels,
    ).map_err(|e| format!("Failed to decode input: {}", e))?;
    
    let decoded_source = DecodedSource::Symphonia(source);
    
    // Create resampler
    let dst_rate = NonZero::new(dst_sample_rate).ok_or("Invalid dst sample rate")?;
    let mut resampler = RubatoResampler::new(decoded_source, dst_rate).map_err(|e| format!("Resampler creation failed: {}", e))?;
    
    // Create temp output file
    let temp_dir = std::env::temp_dir();
    let output_path = temp_dir.join(format!("audion_preload_resampled_{}_{}.wav", 
        std::process::id(), 
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    
    let mut output_file = BufWriter::new(File::create(&output_path).map_err(|e| format!("Failed to create output: {}", e))?);
    
    // Write WAV header (placeholder - will update after)
    let mut wav_header = vec![0u8; 44];
    output_file.write_all(&wav_header).map_err(|e| format!("Failed to write header placeholder: {}", e))?;
    
    let mut total_frames = 0u64;
    let mut sample_buf = vec![0.0f32; 4096];
    
    // Process all samples
    loop {
        let mut frames_written = 0;
        for frame_idx in 0..sample_buf.len() / dst_channels as usize {
            if let Some(sample) = resampler.next() {
                sample_buf[frames_written] = sample;
                frames_written += 1;
            } else {
                break;
            }
        }
        
        if frames_written == 0 {
            break;
        }
        
        // Write samples as 16-bit PCM
        for i in 0..frames_written {
            let sample = sample_buf[i].clamp(-1.0, 1.0);
            let sample_i16 = (sample * i16::MAX as f32) as i16;
            output_file.write_all(&sample_i16.to_le_bytes()).map_err(|e| format!("Failed to write sample: {}", e))?;
        }
        
        total_frames += frames_written as u64;
    }
    
    output_file.flush().map_err(|e| format!("Failed to flush output: {}", e))?;
    
    // Update WAV header with correct sizes
    let data_size = total_frames * dst_channels as u64 * 2; // 2 bytes per sample (16-bit)
    let file_size = 36 + data_size;
    
    // Write RIFF header
    output_file.seek(SeekFrom::Start(0)).map_err(|e| format!("Seek failed: {}", e))?;
    output_file.write_all(b"RIFF").map_err(|e| format!("Write RIFF failed: {}", e))?;
    output_file.write_all(&file_size.to_le_bytes()).map_err(|e| format!("Write file_size failed: {}", e))?;
    output_file.write_all(b"WAVE").map_err(|e| format!("Write WAVE failed: {}", e))?;
    output_file.write_all(b"fmt ").map_err(|e| format!("Write fmt failed: {}", e))?;
    output_file.write_all(&16u32.to_le_bytes()).map_err(|e| format!("Write fmt size failed: {}", e))?; // PCM format chunk size
    output_file.write_all(&1u16.to_le_bytes()).map_err(|e| format!("Write audio format failed: {}", e))?; // PCM
    output_file.write_all(&dst_channels.to_le_bytes()).map_err(|e| format!("Write channels failed: {}", e))?;
    output_file.write_all(&dst_sample_rate.to_le_bytes()).map_err(|e| format!("Write sample rate failed: {}", e))?;
    let byte_rate = dst_sample_rate * dst_channels as u32 * 2;
    output_file.write_all(&byte_rate.to_le_bytes()).map_err(|e| format!("Write byte rate failed: {}", e))?;
    let block_align = dst_channels as u16 * 2;
    output_file.write_all(&block_align.to_le_bytes()).map_err(|e| format!("Write block align failed: {}", e))?;
    output_file.write_all(&16u16.to_le_bytes()).map_err(|e| format!("Write bits per sample failed: {}", e))?; // 16-bit
    output_file.write_all(b"data").map_err(|e| format!("Write data chunk failed: {}", e))?;
    output_file.write_all(&data_size.to_le_bytes()).map_err(|e| format!("Write data size failed: {}", e))?;
    
    output_file.flush().map_err(|e| format!("Final flush failed: {}", e))?;
    
    Ok(output_path.to_string_lossy().to_string())
}