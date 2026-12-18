## Audion v1.6.4

Streaming tracks from YouTube and other plugins now start playing right away instead of waiting for the full song to finish downloading, and the download progress bar in the player stays accurate.

### Bug Fixes

- Fixed streaming tracks (such as YouTube and plugin streams) staying stuck on loading until the entire song finished downloading before playback began.
- Fixed the player bar's download progress indicator resetting to zero and restarting as soon as playback started because the next track's preload was sharing the same progress bar.
- Fixed Opus streams (such as YouTube WebM audio) being downloaded twice before playing.
- Fixed the download progress bar jumping to 100% early while reading stream metadata or seeking.
- Fixed fast-loading and cached streams occasionally staying stuck in a loading state after playback had already started.

### Mobile & UI Improvements

- **Native Gestures & Motion**: Improved Full-Screen Player drag-to-dismiss with a unified sheet background, reactive scrim, and rounded top corners; added velocity-aware horizontal artwork swipe-to-skip; added iOS left-edge swipe-back navigation; and improved scrollable bottom-sheet drag and scrollable mobile context submenus.
- **Haptic Feedback**: Added cross-platform tactile feedback (with reduced-motion support) across playback controls, swipe thresholds, long-press, bottom navigation, and context menus.
- **Navigation & Shortcuts**: Added a Search shortcut and pull-to-refresh rescan on Mobile Home, moved Add Folder/Rescan into a header actions menu, made quick-access chips a single scrollable row, added active-tab re-tap to pop Library views or scroll to top, and added horizontal swipe between Library sub-tabs with semantic view transitions and auto-collapsing top bar.
- **Visual Polish & Accessibility**: Compacted mobile nav/mini-player chrome, unified light-mode violet accents and `--text-on-accent` contrast, added platform-tuned surface tokens and scoped reduced-effects mode (`$lowPowerVisuals`), added an iOS-safe CSS fallback for the mesh gradient background, raised touch targets to `44px` minimum, and restored pinch-to-zoom accessibility.
