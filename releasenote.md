## Audion v1.6.4

Streaming tracks from YouTube and other plugins now start playing right away instead of waiting for the full song to finish downloading, and the download progress bar in the player stays accurate.

### Bug Fixes

- Fixed streaming tracks (such as YouTube and plugin streams) staying stuck on loading until the entire song finished downloading before playback began.
- Fixed the player bar's download progress indicator resetting to zero and restarting as soon as playback started because the next track's preload was sharing the same progress bar.
- Fixed Opus streams (such as YouTube WebM audio) being downloaded twice before playing.
- Fixed the download progress bar jumping to 100% early while reading stream metadata or seeking.
- Fixed fast-loading and cached streams occasionally staying stuck in a loading state after playback had already started.
