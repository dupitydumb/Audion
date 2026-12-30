// Re-exports everything — all consumers import from here, zero import changes needed.

// Stores and types
export type { ActiveBackend, PlaybackContext } from './stores';
export {
    activeBackend, currentTrack, currentTrackId, currentTime, duration, bufferedProgress,
    isPlaying, isTrackLoading, queue, queueIndex, userQueueCount, volume, localVolume, shuffle, repeat,
    shuffledIndices, shuffledIndex, playbackContext, currentPlaylistId,
    currentAlbumId, currentArtistName, pluginEvents,
    sliderToAudioVolume, audioVolumeToSlider, isStreaming, shouldFollowDeviceMediaVolume,
} from './stores';

// Playback controls
export {
    playTrack, playTrackById, playTracks, playFromQueue,
    togglePlay, pause, resume, dismissPlayer,
    nextTrack, previousTrack,
    seek, setVolume,
    toggleShuffle, cycleRepeat,
    stripFetchedCoversFromPlayer,
    registerSleepTimerHooks,
    syncPlayerQueue,
} from './playback';

// Queue management
export {
    playNext, addToQueue, appendToQueue, removeFromQueue, reorderQueue, clearUpcoming,
    isPlaylistPlaying, isAlbumPlaying, isArtistPlaying,
    progress,
    savedQueues, saveCurrentQueueAs, deleteSavedQueue,
    type SavedQueueSlot,
} from './queue';

// Backend lifecycle
export { initAudioBackend, cleanupPlayer, shutdownPlayer, openAssociatedFile } from './backend';

// Remote
export { sendRemoteCommand, transferPlayback, resolveRemoteTrackObject, syncRemoteTicker, exitRemoteSession } from './remote';

// Media session / SMTC (consumed directly by persist.ts for restoring
// last-played-track state into the os media controls on startup
export { updateSmtcMetadata, updateSmtcPlaybackState, dispatchSmtcEvent } from './media-session';

// Visualizer access
export { getHtml5Analyser } from '../../services/html5-audio';

// Adaptive playback clock cadence
export { acquireHighFreqClock } from './reckoning';