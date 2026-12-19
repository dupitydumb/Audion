package com.audionplayer.audion

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioMixerAttributes
import android.media.AudioTrack
import android.os.Build
import org.json.JSONObject
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Android 14+ (API 34+) bit-perfect USB DAC audio output bridge.
 *
 * Uses AudioManager.setPreferredMixerAttributes(MIXER_BEHAVIOR_BIT_PERFECT)
 * paired with a dedicated AudioTrack bound to the USB AudioDeviceInfo.
 */
object AndroidExclusiveAudio {

    private data class ActiveSession(
        val track: AudioTrack,
        val device: AudioDeviceInfo,
        val attrs: AudioAttributes,
    )

    private var appContext: Context? = null
    private val initialized = AtomicBoolean(false)
    private val nextHandle = AtomicLong(1L)
    private val sessions = ConcurrentHashMap<Long, ActiveSession>()

    @JvmStatic
    fun init(context: Context) {
        appContext = context.applicationContext
        if (!initialized.compareAndSet(false, true)) {
            return
        }

        val audioManager = appContext?.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return
        audioManager.registerAudioDeviceCallback(object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(addedDevices: Array<out AudioDeviceInfo>) {
                if (addedDevices.any { it.isSink && isUsbAudioDevice(it) }) {
                    AudionLibraryBridge.notifyAudioRouteChanged(hasConnectedUsbDac())
                }
            }

            override fun onAudioDevicesRemoved(removedDevices: Array<out AudioDeviceInfo>) {
                if (removedDevices.any { it.isSink && isUsbAudioDevice(it) }) {
                    AudionLibraryBridge.notifyAudioRouteChanged(hasConnectedUsbDac())
                }
            }
        }, null)
    }

    @JvmStatic
    fun isBitPerfectSupported(): Boolean {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE // API 34
    }

    @JvmStatic
    fun hasConnectedUsbDac(): Boolean {
        val audioManager = appContext?.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return false
        return findUsbOutputDevice(audioManager) != null
    }

    private fun isUsbAudioDevice(device: AudioDeviceInfo): Boolean {
        return device.type == AudioDeviceInfo.TYPE_USB_DEVICE ||
            device.type == AudioDeviceInfo.TYPE_USB_HEADSET
    }

    private fun findUsbOutputDevice(audioManager: AudioManager): AudioDeviceInfo? {
        val devices = audioManager.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        return devices.firstOrNull { it.isSink && isUsbAudioDevice(it) }
    }

    @JvmStatic
    fun acquireBitPerfectSession(
        sampleRate: Int,
        channels: Int,
        preferredBitDepth: Int,
    ): String {
        if (!isBitPerfectSupported()) {
            return errorJson("Requires Android 14 (API 34) or newer for bit-perfect USB DAC output.")
        }

        val ctx = appContext ?: return errorJson("Android audio context not initialized.")
        val audioManager = ctx.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
            ?: return errorJson("AudioManager unavailable.")

        val usbDevice = findUsbOutputDevice(audioManager)
            ?: return errorJson("No USB DAC connected.")

        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return errorJson("Requires Android 14 (API 34) or newer.")
        }

        val mediaAttrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
            .build()

        val supported = try {
            audioManager.getSupportedMixerAttributes(usbDevice)
        } catch (e: Exception) {
            return errorJson("Failed to query USB DAC mixer attributes: ${e.message}")
        }

        val bitPerfectCandidates = supported.filter { attrs ->
            attrs.mixerBehavior == AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT &&
                attrs.format.sampleRate == sampleRate &&
                attrs.format.channelCount == channels
        }

        if (bitPerfectCandidates.isEmpty()) {
            return errorJson("USB DAC does not support bit-perfect ${sampleRate} Hz / ${channels} ch.")
        }

        val encodingOrder = if (preferredBitDepth >= 24) {
            listOf(
                AudioFormat.ENCODING_PCM_24BIT_PACKED,
                AudioFormat.ENCODING_PCM_32BIT,
                AudioFormat.ENCODING_PCM_FLOAT,
                AudioFormat.ENCODING_PCM_16BIT,
            )
        } else {
            listOf(
                AudioFormat.ENCODING_PCM_16BIT,
                AudioFormat.ENCODING_PCM_24BIT_PACKED,
                AudioFormat.ENCODING_PCM_32BIT,
                AudioFormat.ENCODING_PCM_FLOAT,
            )
        }

        val chosenAttrs = encodingOrder
            .firstNotNullOfOrNull { enc -> bitPerfectCandidates.firstOrNull { it.format.encoding == enc } }
            ?: bitPerfectCandidates.first()

        val setOk = try {
            audioManager.setPreferredMixerAttributes(mediaAttrs, usbDevice, chosenAttrs)
        } catch (e: Exception) {
            return errorJson("setPreferredMixerAttributes failed: ${e.message}")
        }

        if (!setOk) {
            return errorJson("USB DAC refused bit-perfect mixer attributes.")
        }

        val activeAttrs = try {
            audioManager.getPreferredMixerAttributes(mediaAttrs, usbDevice)
        } catch (_: Exception) {
            null
        }
        if (activeAttrs != null && activeAttrs.mixerBehavior != AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT) {
            runCatching { audioManager.clearPreferredMixerAttributes(mediaAttrs, usbDevice) }
            return errorJson("Android AudioFlinger did not activate bit-perfect mixer mode.")
        }

        val chosenFormat = chosenAttrs.format
        val sampleFormatLabel = when (chosenFormat.encoding) {
            AudioFormat.ENCODING_PCM_24BIT_PACKED -> "s24le"
            AudioFormat.ENCODING_PCM_32BIT -> "s32le"
            AudioFormat.ENCODING_PCM_FLOAT -> "f32le"
            AudioFormat.ENCODING_PCM_16BIT -> "s16le"
            else -> {
                runCatching { audioManager.clearPreferredMixerAttributes(mediaAttrs, usbDevice) }
                return errorJson("Unsupported negotiated PCM encoding: ${chosenFormat.encoding}")
            }
        }

        val bytesPerSample = when (chosenFormat.encoding) {
            AudioFormat.ENCODING_PCM_24BIT_PACKED -> 3
            AudioFormat.ENCODING_PCM_32BIT, AudioFormat.ENCODING_PCM_FLOAT -> 4
            AudioFormat.ENCODING_PCM_16BIT -> 2
            else -> 4
        }

        val minBufBytes = AudioTrack.getMinBufferSize(
            chosenFormat.sampleRate,
            chosenFormat.channelMask,
            chosenFormat.encoding,
        )
        if (minBufBytes <= 0) {
            runCatching { audioManager.clearPreferredMixerAttributes(mediaAttrs, usbDevice) }
            return errorJson("AudioTrack.getMinBufferSize failed ($minBufBytes).")
        }

        val targetBufBytes = maxOf(minBufBytes * 4, (chosenFormat.sampleRate * channels * bytesPerSample) / 10)

        val track = try {
            AudioTrack.Builder()
                .setAudioAttributes(mediaAttrs)
                .setAudioFormat(chosenFormat)
                .setBufferSizeInBytes(targetBufBytes)
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
        } catch (e: Exception) {
            runCatching { audioManager.clearPreferredMixerAttributes(mediaAttrs, usbDevice) }
            return errorJson("Failed to build bit-perfect AudioTrack: ${e.message}")
        }

        track.preferredDevice = usbDevice
        try {
            track.play()
        } catch (e: Exception) {
            runCatching { track.release() }
            runCatching { audioManager.clearPreferredMixerAttributes(mediaAttrs, usbDevice) }
            return errorJson("AudioTrack.play() failed: ${e.message}")
        }

        val handle = nextHandle.getAndIncrement()
        sessions[handle] = ActiveSession(track = track, device = usbDevice, attrs = mediaAttrs)

        val deviceName = usbDevice.productName?.toString()?.takeIf { it.isNotBlank() } ?: "USB DAC"
        return JSONObject().apply {
            put("ok", true)
            put("handle", handle)
            put("sampleRate", chosenFormat.sampleRate)
            put("channels", chosenFormat.channelCount)
            put("sampleFormat", sampleFormatLabel)
            put("deviceName", deviceName)
        }.toString()
    }

    @JvmStatic
    fun writeAudioFrames(handle: Long, buffer: ByteBuffer, numBytes: Int): Int {
        val session = sessions[handle] ?: return -1
        if (numBytes <= 0) return 0
        return try {
            buffer.position(0)
            buffer.limit(numBytes)
            session.track.write(buffer, numBytes, AudioTrack.WRITE_BLOCKING)
        } catch (_: Exception) {
            -1
        }
    }

    @JvmStatic
    fun releaseBitPerfectSession(handle: Long) {
        val session = sessions.remove(handle) ?: return
        runCatching {
            session.track.pause()
            session.track.flush()
            session.track.stop()
            session.track.release()
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val audioManager = appContext?.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
            runCatching {
                audioManager?.clearPreferredMixerAttributes(session.attrs, session.device)
            }
        }
    }

    private fun errorJson(message: String): String {
        return JSONObject().apply {
            put("ok", false)
            put("error", message)
        }.toString()
    }
}
