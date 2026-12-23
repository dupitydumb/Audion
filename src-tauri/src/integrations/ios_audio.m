#import <AVFoundation/AVFoundation.h>
#import <MediaPlayer/MediaPlayer.h>
#import <UIKit/UIKit.h>
#import <Foundation/Foundation.h>

// Implemented in Rust (src/integrations/ios_audio.rs)
extern void audion_ios_remote_event(int32_t kind, double position_secs);
extern void audion_ios_interruption_event(int32_t kind);
extern void audion_ios_route_changed_event(int32_t has_usb_dac);
extern void audion_ios_avplayer_event(int32_t kind, double pos_secs, double dur_secs, const char *msg);

// Forward declarations for functions defined later in this translation unit
void audion_ios_now_playing_set_playback(int32_t is_playing, double position_secs);
void audion_ios_now_playing_set_metadata(
    const char *title_c,
    const char *artist_c,
    const char *album_c,
    double duration_secs,
    const char *cover_path_c
);

static AVQueuePlayer *gAvPlayer = nil;
static AVPlayerItem *gAvCurrentItem = nil;
static id gAvTimeObserver = nil;
static id gAvEndObserver = nil;
static id gAvFailObserver = nil;
static BOOL gAvStatusObserved = NO;
static void *kAudionItemStatusContext = &kAudionItemStatusContext;
static void *kAudionNextItemStatusContext = &kAudionNextItemStatusContext;
static uint64_t gAvSessionSeq = 0;

// Pre-queued next track state for seamless native AVQueuePlayer transitions (keeps background audio alive)
static AVPlayerItem *gAvNextItem = nil;
static id gAvNextFailObserver = nil;
static BOOL gAvNextStatusObserved = NO;
static int64_t gAvNextTrackId = 0;
static NSString *gAvNextTitle = nil;
static NSString *gAvNextArtist = nil;
static NSString *gAvNextAlbum = nil;
static double gAvNextDuration = 0.0;
static NSString *gAvNextCoverPath = nil;

// Thread-safe cached playback snapshot updated on main queue
static double gAvCachedPos = 0.0;
static double gAvCachedDur = 0.0;
static int32_t gAvCachedPlaying = 0;
static double gAvLastCenterDur = 0.0;
static int32_t gAvLastCenterPlaying = -1;
static BOOL gAvShouldBePlaying = NO;
static BOOL gPlaybackActive = NO;
static BOOL gAvInterruptedWhilePlaying = NO;
static BOOL gNativeInterruptedWhilePlaying = NO;
static NSLock *gAvStateLock = nil;
static UIBackgroundTaskIdentifier gAudionBgTask = 0;
static BOOL gAudionBgTaskActive = NO;

@interface AudionAvStatusObserver : NSObject
@end

static AudionAvStatusObserver *gAvStatusObserverObj = nil;

static void audion_detach_next_observers_locked_main(void);
static void audion_clear_next_state_locked_main(void);

@implementation AudionAvStatusObserver
- (void)observeValueForKeyPath:(NSString *)keyPath
                      ofObject:(id)object
                        change:(NSDictionary<NSKeyValueChangeKey,id> *)change
                       context:(void *)context {
    (void)change;
    if (![keyPath isEqualToString:@"status"]) {
        return;
    }
    if (context == kAudionNextItemStatusContext) {
        AVPlayerItem *nextItem = (AVPlayerItem *)object;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (nextItem == gAvNextItem && nextItem.status == AVPlayerItemStatusFailed) {
                NSLog(@"[Audion iOS] Preloaded next AVPlayerItem failed while idle: %@", nextItem.error);
                audion_clear_next_state_locked_main();
            }
        });
        return;
    }
    if (context != kAudionItemStatusContext) {
        return;
    }
    AVPlayerItem *item = (AVPlayerItem *)object;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (item != gAvCurrentItem) return;
        if (item.status == AVPlayerItemStatusFailed) {
            NSError *err = item.error;
            const char *msg = err ? err.localizedDescription.UTF8String : "AVPlayer item failed to load";
            gAvShouldBePlaying = NO;
            audion_ios_avplayer_event(2, 0.0, 0.0, msg);
        }
    });
}
@end

static void audion_ensure_status_observer(void) {
    static dispatch_once_t obsOnce;
    dispatch_once(&obsOnce, ^{
        gAvStatusObserverObj = [[AudionAvStatusObserver alloc] init];
    });
}

static void audion_detach_item_observers_locked_main(void) {
    NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
    if (gAvEndObserver) {
        [center removeObserver:gAvEndObserver];
        gAvEndObserver = nil;
    }
    if (gAvFailObserver) {
        [center removeObserver:gAvFailObserver];
        gAvFailObserver = nil;
    }
    if (gAvStatusObserved && gAvCurrentItem && gAvStatusObserverObj) {
        @try {
            [gAvCurrentItem removeObserver:gAvStatusObserverObj forKeyPath:@"status" context:kAudionItemStatusContext];
        } @catch (NSException *ex) {
            (void)ex;
        }
        gAvStatusObserved = NO;
    }
}

static void audion_detach_next_observers_locked_main(void) {
    NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
    if (gAvNextFailObserver) {
        [center removeObserver:gAvNextFailObserver];
        gAvNextFailObserver = nil;
    }
    if (gAvNextStatusObserved && gAvNextItem && gAvStatusObserverObj) {
        @try {
            [gAvNextItem removeObserver:gAvStatusObserverObj forKeyPath:@"status" context:kAudionNextItemStatusContext];
        } @catch (NSException *ex) {
            (void)ex;
        }
        gAvNextStatusObserved = NO;
    }
}

static void audion_clear_next_state_locked_main(void) {
    audion_detach_next_observers_locked_main();
    if (gAvPlayer && gAvNextItem) {
        [gAvPlayer removeItem:gAvNextItem];
    }
    gAvNextItem = nil;
    gAvNextTrackId = 0;
    gAvNextTitle = nil;
    gAvNextArtist = nil;
    gAvNextAlbum = nil;
    gAvNextDuration = 0.0;
    gAvNextCoverPath = nil;
}

void audion_ios_begin_bg_task(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gAudionBgTaskActive && gAudionBgTask != UIBackgroundTaskInvalid) {
            return;
        }
        UIApplication *app = [UIApplication sharedApplication];
        gAudionBgTask = [app beginBackgroundTaskWithName:@"AudionAudioTransition" expirationHandler:^{
            if (gAudionBgTaskActive && gAudionBgTask != UIBackgroundTaskInvalid) {
                [app endBackgroundTask:gAudionBgTask];
                gAudionBgTask = UIBackgroundTaskInvalid;
                gAudionBgTaskActive = NO;
            }
        }];
        gAudionBgTaskActive = (gAudionBgTask != UIBackgroundTaskInvalid);
    });
}

void audion_ios_end_bg_task(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gAudionBgTaskActive && gAudionBgTask != UIBackgroundTaskInvalid) {
            [[UIApplication sharedApplication] endBackgroundTask:gAudionBgTask];
            gAudionBgTask = UIBackgroundTaskInvalid;
        }
        gAudionBgTaskActive = NO;
    });
}

static void audion_ensure_state_lock(void) {
    static dispatch_once_t lockOnce;
    dispatch_once(&lockOnce, ^{
        gAvStateLock = [[NSLock alloc] init];
    });
}

static void audion_update_cached_state(double pos, double dur, int32_t playing) {
    audion_ensure_state_lock();
    [gAvStateLock lock];
    if (isfinite(pos) && pos >= 0.0) gAvCachedPos = pos;
    if (isfinite(dur) && dur > 0.0) gAvCachedDur = dur;
    gAvCachedPlaying = playing;
    [gAvStateLock unlock];
}

static void audion_reset_cached_state(void) {
    audion_ensure_state_lock();
    [gAvStateLock lock];
    gAvCachedPos = 0.0;
    gAvCachedDur = 0.0;
    gAvCachedPlaying = 0;
    [gAvStateLock unlock];
}

static void audion_configure_and_activate_session(void) {
    AVAudioSession *session = [AVAudioSession sharedInstance];
    NSError *error = nil;

    if (![session setCategory:AVAudioSessionCategoryPlayback
                         mode:AVAudioSessionModeDefault
                      options:0
                        error:&error]) {
        NSLog(@"[Audion iOS] Failed to set AVAudioSessionCategoryPlayback: %@", error);
    }

    error = nil;
    if (![session setActive:YES error:&error]) {
        NSLog(@"[Audion iOS] Failed to activate AVAudioSession: %@", error);
    }
}

static void audion_deactivate_session(void) {
    if (gPlaybackActive || gAvShouldBePlaying || (gAvPlayer && gAvPlayer.rate > 0.01f)) {
        NSLog(@"[Audion iOS] Skipping AVAudioSession deactivation while playback is active");
        return;
    }
    NSError *error = nil;
    if (![[AVAudioSession sharedInstance] setActive:NO
                                       withOptions:AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation
                                             error:&error]) {
        NSLog(@"[Audion iOS] Failed to deactivate AVAudioSession: %@", error);
    }
}

static AVAudioSessionPortDescription *audion_find_usb_output_port(void) {
    AVAudioSession *session = [AVAudioSession sharedInstance];
    for (AVAudioSessionPortDescription *port in session.currentRoute.outputs) {
        if ([port.portType isEqualToString:AVAudioSessionPortUSBAudio]) {
            return port;
        }
    }
    return nil;
}

int32_t audion_ios_configure_rate_match(
    double target_rate,
    double *out_actual_rate,
    char *out_port_name,
    int32_t port_name_cap,
    int32_t *out_matched
) {
    AVAudioSessionPortDescription *usbPort = audion_find_usb_output_port();
    if (!usbPort) {
        return 1; // not_usb_dac
    }

    AVAudioSession *session = [AVAudioSession sharedInstance];
    NSError *error = nil;

    if (![session setCategory:AVAudioSessionCategoryPlayback
                         mode:AVAudioSessionModeDefault
                      options:0
                        error:&error]) {
        NSLog(@"[Audion iOS] rate_match setCategory failed: %@", error);
        return -1;
    }

    error = nil;
    if (![session setPreferredSampleRate:target_rate error:&error]) {
        NSLog(@"[Audion iOS] setPreferredSampleRate(%.0f) failed: %@", target_rate, error);
    }

    error = nil;
    if (![session setActive:YES error:&error]) {
        NSLog(@"[Audion iOS] rate_match setActive failed: %@", error);
        return -1;
    }

    double actual = session.sampleRate;
    if (out_actual_rate) {
        *out_actual_rate = actual;
    }
    if (out_matched) {
        *out_matched = (fabs(actual - target_rate) < 1.0) ? 1 : 0;
    }
    if (out_port_name && port_name_cap > 0) {
        const char *utf8 = usbPort.portName.UTF8String;
        if (utf8) {
            snprintf(out_port_name, (size_t)port_name_cap, "%s", utf8);
        } else {
            out_port_name[0] = '\0';
        }
    }
    return 0;
}

void audion_ios_clear_rate_match(void) {
    AVAudioSession *session = [AVAudioSession sharedInstance];
    NSError *error = nil;
    [session setPreferredSampleRate:0.0 error:&error];
}

void audion_ios_audio_activate(void) {
    audion_configure_and_activate_session();
}

void audion_ios_audio_deactivate(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        audion_deactivate_session();
    });
}

void audion_ios_audio_init(void) {
    audion_ensure_state_lock();
    audion_ensure_status_observer();
    audion_configure_and_activate_session();

    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        NSNotificationCenter *center = [NSNotificationCenter defaultCenter];

        [center addObserverForName:AVAudioSessionInterruptionNotification
                            object:[AVAudioSession sharedInstance]
                             queue:[NSOperationQueue mainQueue]
                        usingBlock:^(NSNotification * _Nonnull note) {
            NSDictionary *info = note.userInfo;
            NSNumber *typeNum = info[AVAudioSessionInterruptionTypeKey];
            if (!typeNum) return;

            AVAudioSessionInterruptionType type = (AVAudioSessionInterruptionType)[typeNum unsignedIntegerValue];
            if (type == AVAudioSessionInterruptionTypeBegan) {
                gAvInterruptedWhilePlaying = gAvShouldBePlaying || (gAvPlayer && gAvPlayer.rate > 0.01f);
                gNativeInterruptedWhilePlaying = gPlaybackActive && !gAvInterruptedWhilePlaying;
                audion_ios_interruption_event(1); // pause
            } else if (type == AVAudioSessionInterruptionTypeEnded) {
                BOOL resumeNative = gNativeInterruptedWhilePlaying;
                BOOL resumeAv = gAvInterruptedWhilePlaying;
                gNativeInterruptedWhilePlaying = NO;
                gAvInterruptedWhilePlaying = NO;
                audion_configure_and_activate_session();
                NSNumber *optNum = info[AVAudioSessionInterruptionOptionKey];
                AVAudioSessionInterruptionOptions opts = optNum ? (AVAudioSessionInterruptionOptions)[optNum unsignedIntegerValue] : 0;
                if (opts & AVAudioSessionInterruptionOptionShouldResume) {
                    if (resumeNative) {
                        audion_ios_interruption_event(2); // resume native
                    }
                    if (resumeAv) {
                        audion_ios_interruption_event(3); // resume AVPlayer
                    }
                }
            }
        }];

        [center addObserverForName:AVAudioSessionRouteChangeNotification
                            object:[AVAudioSession sharedInstance]
                             queue:nil
                        usingBlock:^(NSNotification * _Nonnull note) {
            NSDictionary *info = note.userInfo;
            NSNumber *reasonNum = info[AVAudioSessionRouteChangeReasonKey];
            if (!reasonNum) return;

            AVAudioSessionRouteChangeReason reason = (AVAudioSessionRouteChangeReason)[reasonNum unsignedIntegerValue];
            if (reason == AVAudioSessionRouteChangeReasonOldDeviceUnavailable) {
                audion_ios_interruption_event(1); // pause when headphones/AirPods disconnect
            }
            if (reason == AVAudioSessionRouteChangeReasonNewDeviceAvailable ||
                reason == AVAudioSessionRouteChangeReasonOldDeviceUnavailable ||
                reason == AVAudioSessionRouteChangeReasonOverride ||
                reason == AVAudioSessionRouteChangeReasonRouteConfigurationChange ||
                reason == AVAudioSessionRouteChangeReasonCategoryChange) {
                int32_t hasUsb = (audion_find_usb_output_port() != nil) ? 1 : 0;
                audion_ios_route_changed_event(hasUsb);
            }
        }];

        // Re-assert AVAudioSession when entering background only if playback is active;
        // when idle/paused, deactivate the session so iOS can suspend and reclaim audio resources.
        [center addObserverForName:UIApplicationDidEnterBackgroundNotification
                            object:nil
                             queue:[NSOperationQueue mainQueue]
                        usingBlock:^(NSNotification * _Nonnull note) {
            (void)note;
            if (gPlaybackActive || gAvShouldBePlaying) {
                audion_configure_and_activate_session();
                if (gAvPlayer && gAvShouldBePlaying && gAvPlayer.currentItem && gAvPlayer.rate <= 0.01f) {
                    [gAvPlayer play];
                    audion_update_cached_state(gAvCachedPos, gAvCachedDur, 1);
                    audion_ios_avplayer_event(3, gAvCachedPos, gAvCachedDur, "playing");
                }
            } else {
                audion_deactivate_session();
            }
        }];

        [center addObserverForName:UIApplicationWillEnterForegroundNotification
                            object:nil
                             queue:[NSOperationQueue mainQueue]
                        usingBlock:^(NSNotification * _Nonnull note) {
            (void)note;
            if (gPlaybackActive || gAvShouldBePlaying) {
                audion_configure_and_activate_session();
            }
        }];

        [center addObserverForName:AVAudioSessionMediaServicesWereResetNotification
                            object:nil
                             queue:[NSOperationQueue mainQueue]
                        usingBlock:^(NSNotification * _Nonnull note) {
            (void)note;
            gAvSessionSeq += 1;
            gAvShouldBePlaying = NO;
            audion_detach_item_observers_locked_main();
            audion_clear_next_state_locked_main();
            if (gAvPlayer) {
                [gAvPlayer pause];
                [gAvPlayer replaceCurrentItemWithPlayerItem:nil];
                gAvPlayer = nil;
            }
            gAvCurrentItem = nil;
            audion_configure_and_activate_session();
            audion_ios_avplayer_event(2, 0.0, 0.0, "iOS media services were reset");
        }];

        dispatch_async(dispatch_get_main_queue(), ^{
            [[UIApplication sharedApplication] beginReceivingRemoteControlEvents];

            MPRemoteCommandCenter *rcc = [MPRemoteCommandCenter sharedCommandCenter];

            rcc.playCommand.enabled = YES;
            [rcc.playCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent * _Nonnull event) {
                (void)event;
                audion_ios_remote_event(1, 0.0);
                return MPRemoteCommandHandlerStatusSuccess;
            }];

            rcc.pauseCommand.enabled = YES;
            [rcc.pauseCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent * _Nonnull event) {
                (void)event;
                audion_ios_remote_event(2, 0.0);
                return MPRemoteCommandHandlerStatusSuccess;
            }];

            rcc.togglePlayPauseCommand.enabled = YES;
            [rcc.togglePlayPauseCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent * _Nonnull event) {
                (void)event;
                audion_ios_remote_event(3, 0.0);
                return MPRemoteCommandHandlerStatusSuccess;
            }];

            rcc.nextTrackCommand.enabled = YES;
            [rcc.nextTrackCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent * _Nonnull event) {
                (void)event;
                audion_ios_remote_event(4, 0.0);
                return MPRemoteCommandHandlerStatusSuccess;
            }];

            rcc.previousTrackCommand.enabled = YES;
            [rcc.previousTrackCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent * _Nonnull event) {
                (void)event;
                audion_ios_remote_event(5, 0.0);
                return MPRemoteCommandHandlerStatusSuccess;
            }];

            rcc.changePlaybackPositionCommand.enabled = YES;
            [rcc.changePlaybackPositionCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent * _Nonnull event) {
                if ([event isKindOfClass:[MPChangePlaybackPositionCommandEvent class]]) {
                    MPChangePlaybackPositionCommandEvent *posEvent = (MPChangePlaybackPositionCommandEvent *)event;
                    audion_ios_remote_event(6, posEvent.positionTime);
                    return MPRemoteCommandHandlerStatusSuccess;
                }
                return MPRemoteCommandHandlerStatusCommandFailed;
            }];
        });
    });
}

// =============================================================================
// NATIVE AVQUEUEPLAYER STREAM ENGINE (keeps HTTP/HTTPS/HLS streams playing & auto-advancing in background)
// =============================================================================

static void audion_attach_item_observers_locked_main(AVPlayerItem *item, uint64_t seq) {
    audion_detach_item_observers_locked_main();
    audion_ensure_status_observer();
    gAvCurrentItem = item;
    if (!item) return;

    [item addObserver:gAvStatusObserverObj
           forKeyPath:@"status"
              options:NSKeyValueObservingOptionNew | NSKeyValueObservingOptionInitial
              context:kAudionItemStatusContext];
    gAvStatusObserved = YES;

    NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
    gAvEndObserver = [center addObserverForName:AVPlayerItemDidPlayToEndTimeNotification
                                         object:item
                                          queue:[NSOperationQueue mainQueue]
                                     usingBlock:^(NSNotification * _Nonnull note) {
        (void)note;
        if (seq != gAvSessionSeq) return;

        if (gAvNextItem && gAvPlayer && ([gAvPlayer.items containsObject:gAvNextItem] || gAvPlayer.currentItem == gAvNextItem)) {
            AVPlayerItem *promoted = gAvNextItem;
            int64_t nextTrackId = gAvNextTrackId;
            NSString *nextTitle = gAvNextTitle;
            NSString *nextArtist = gAvNextArtist;
            NSString *nextAlbum = gAvNextAlbum;
            double nextDur = gAvNextDuration;
            NSString *nextCover = gAvNextCoverPath;

            audion_detach_next_observers_locked_main();
            gAvNextItem = nil;
            gAvNextTrackId = 0;
            gAvNextTitle = nil;
            gAvNextArtist = nil;
            gAvNextAlbum = nil;
            gAvNextDuration = 0.0;
            gAvNextCoverPath = nil;

            gAvSessionSeq += 1;
            uint64_t nextSeq = gAvSessionSeq;
            gAvShouldBePlaying = YES;
            gAvLastCenterDur = 0.0;
            gAvLastCenterPlaying = -1;

            audion_reset_cached_state();
            audion_update_cached_state(0.0, nextDur, 1);

            audion_attach_item_observers_locked_main(promoted, nextSeq);

            if (nextTitle && nextTitle.length > 0) {
                audion_ios_now_playing_set_metadata(
                    nextTitle.UTF8String,
                    nextArtist ? nextArtist.UTF8String : NULL,
                    nextAlbum ? nextAlbum.UTF8String : NULL,
                    nextDur,
                    nextCover ? nextCover.UTF8String : NULL
                );
            }
            audion_ios_now_playing_set_playback(1, 0.0);

            if (gAvPlayer.rate <= 0.01f) {
                [gAvPlayer play];
            }

            char idBuf[32];
            snprintf(idBuf, sizeof(idBuf), "%lld", (long long)nextTrackId);
            audion_ios_avplayer_event(5, 0.0, nextDur, idBuf);
            return;
        }

        gAvShouldBePlaying = NO;
        audion_update_cached_state(gAvCachedDur, gAvCachedDur, 0);
        audion_ios_avplayer_event(1, gAvCachedDur, gAvCachedDur, "ended");
    }];

    gAvFailObserver = [center addObserverForName:AVPlayerItemFailedToPlayToEndTimeNotification
                                          object:item
                                           queue:[NSOperationQueue mainQueue]
                                      usingBlock:^(NSNotification * _Nonnull note) {
        if (seq != gAvSessionSeq) return;
        NSError *err = note.userInfo[AVPlayerItemFailedToPlayToEndTimeErrorKey];
        const char *msg = err ? err.localizedDescription.UTF8String : "AVPlayer failed to play";
        gAvShouldBePlaying = NO;
        audion_reset_cached_state();
        audion_ios_avplayer_event(2, 0.0, 0.0, msg);
    }];
}

static void audion_cleanup_avplayer_locked_main(void) {
    audion_detach_item_observers_locked_main();
    audion_clear_next_state_locked_main();
    if (gAvTimeObserver && gAvPlayer) {
        [gAvPlayer removeTimeObserver:gAvTimeObserver];
        gAvTimeObserver = nil;
    }
    if (gAvPlayer) {
        [gAvPlayer pause];
        [gAvPlayer removeAllItems];
    }
    gAvCurrentItem = nil;
    audion_reset_cached_state();
    gAvLastCenterDur = 0.0;
    gAvLastCenterPlaying = -1;
}

static AVURLAsset *audion_make_avurl_asset(NSURL *nsUrl, const char *headers_json_c) {
    if (headers_json_c && headers_json_c[0] != '\0') {
        NSData *data = [NSData dataWithBytes:headers_json_c length:strlen(headers_json_c)];
        id parsed = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
        if ([parsed isKindOfClass:[NSDictionary class]] && [(NSDictionary *)parsed count] > 0) {
            NSMutableDictionary<NSString *, NSString *> *cleanHeaders = [NSMutableDictionary dictionary];
            [(NSDictionary *)parsed enumerateKeysAndObjectsUsingBlock:^(id key, id val, BOOL *stop) {
                (void)stop;
                if ([key isKindOfClass:[NSString class]] && [val isKindOfClass:[NSString class]]) {
                    cleanHeaders[(NSString *)key] = (NSString *)val;
                }
            }];
            if (cleanHeaders.count > 0) {
                return [AVURLAsset URLAssetWithURL:nsUrl options:@{ @"AVURLAssetHTTPHeaderFieldsKey": cleanHeaders }];
            }
        }
    }
    return [AVURLAsset URLAssetWithURL:nsUrl options:nil];
}

void audion_ios_avplayer_play(const char *url_c, const char *headers_json_c, double volume, double start_secs) {
    if (!url_c) return;
    NSString *urlStr = [NSString stringWithUTF8String:url_c];
    if (!urlStr || urlStr.length == 0) return;
    NSString *headersJson = headers_json_c ? [NSString stringWithUTF8String:headers_json_c] : nil;

    dispatch_async(dispatch_get_main_queue(), ^{
        audion_configure_and_activate_session();
        audion_cleanup_avplayer_locked_main();

        gAvSessionSeq += 1;
        uint64_t seq = gAvSessionSeq;

        NSURL *nsUrl = [NSURL URLWithString:urlStr];
        if (!nsUrl) {
            audion_ios_avplayer_event(2, 0.0, 0.0, "Invalid stream URL");
            return;
        }

        AVURLAsset *asset = audion_make_avurl_asset(nsUrl, headersJson ? headersJson.UTF8String : NULL);
        AVPlayerItem *item = [AVPlayerItem playerItemWithAsset:asset];

        if (!gAvPlayer) {
            gAvPlayer = [[AVQueuePlayer alloc] initWithItems:@[item]];
            gAvPlayer.actionAtItemEnd = AVPlayerActionAtItemEndAdvance;
            gAvPlayer.automaticallyWaitsToMinimizeStalling = YES;
            if (@available(iOS 15.0, *)) {
                gAvPlayer.audiovisualBackgroundPlaybackPolicy = AVPlayerAudiovisualBackgroundPlaybackPolicyContinuesIfPossible;
            }
        } else {
            [gAvPlayer removeAllItems];
            [gAvPlayer insertItem:item afterItem:nil];
            gAvPlayer.actionAtItemEnd = AVPlayerActionAtItemEndAdvance;
            if (@available(iOS 15.0, *)) {
                gAvPlayer.audiovisualBackgroundPlaybackPolicy = AVPlayerAudiovisualBackgroundPlaybackPolicyContinuesIfPossible;
            }
        }
        gAvShouldBePlaying = YES;

        float clampedVol = (float)fmax(0.0, fmin(1.0, volume));
        gAvPlayer.volume = clampedVol;

        audion_attach_item_observers_locked_main(item, seq);

        CMTime interval = CMTimeMakeWithSeconds(0.25, NSEC_PER_SEC);
        __weak AVQueuePlayer *weakPlayer = gAvPlayer;
        gAvTimeObserver = [gAvPlayer addPeriodicTimeObserverForInterval:interval
                                                                 queue:dispatch_get_main_queue()
                                                            usingBlock:^(CMTime time) {
            if (!weakPlayer) return;
            AVPlayerItem *curItem = weakPlayer.currentItem;
            if (curItem != gAvCurrentItem) return;
            double pos = CMTimeGetSeconds(time);
            double dur = curItem ? CMTimeGetSeconds(curItem.duration) : 0.0;
            if (!isfinite(pos) || pos < 0.0) pos = 0.0;
            if (!isfinite(dur) || dur < 0.0) dur = 0.0;
            int32_t playing = (weakPlayer.rate > 0.01f) ? 1 : 0;
            audion_update_cached_state(pos, dur, playing);
            if ((dur > 0.0 && fabs(dur - gAvLastCenterDur) > 0.5) || playing != gAvLastCenterPlaying) {
                gAvLastCenterDur = dur > 0.0 ? dur : gAvLastCenterDur;
                gAvLastCenterPlaying = playing;
                MPNowPlayingInfoCenter *center = [MPNowPlayingInfoCenter defaultCenter];
                NSMutableDictionary *info = center.nowPlayingInfo
                    ? [center.nowPlayingInfo mutableCopy]
                    : [NSMutableDictionary dictionary];
                if (dur > 0.0) {
                    info[MPMediaItemPropertyPlaybackDuration] = @(dur);
                }
                info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @(pos);
                info[MPNowPlayingInfoPropertyPlaybackRate] = playing ? @(1.0) : @(0.0);
                center.nowPlayingInfo = info;
            }
            audion_ios_avplayer_event(4, pos, dur, playing ? "playing" : "paused");
        }];

        if (start_secs > 0.0) {
            CMTime target = CMTimeMakeWithSeconds(start_secs, NSEC_PER_SEC);
            [gAvPlayer seekToTime:target toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero completionHandler:^(BOOL finished) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (!finished || seq != gAvSessionSeq || !gAvShouldBePlaying || !gAvPlayer) return;
                    double cachedDur = 0.0;
                    if (gAvStateLock) {
                        [gAvStateLock lock];
                        cachedDur = gAvCachedDur;
                        [gAvStateLock unlock];
                    }
                    [gAvPlayer play];
                    audion_update_cached_state(start_secs, cachedDur, 1);
                    audion_ios_now_playing_set_playback(1, start_secs);
                    audion_ios_avplayer_event(3, start_secs, cachedDur, "playing");
                });
            }];
        } else {
            [gAvPlayer play];
            audion_update_cached_state(0.0, 0.0, 1);
            audion_ios_now_playing_set_playback(1, 0.0);
            audion_ios_avplayer_event(3, 0.0, 0.0, "playing");
        }
    });
}

void audion_ios_avplayer_set_next(
    int64_t track_id,
    const char *url_c,
    const char *headers_json_c,
    const char *title_c,
    const char *artist_c,
    const char *album_c,
    double duration_secs,
    const char *cover_path_c
) {
    if (!url_c || track_id == 0) return;
    NSString *urlStr = [NSString stringWithUTF8String:url_c];
    if (!urlStr || urlStr.length == 0) return;
    NSString *headersJson = headers_json_c ? [NSString stringWithUTF8String:headers_json_c] : nil;

    NSString *title = title_c ? [NSString stringWithUTF8String:title_c] : nil;
    NSString *artist = artist_c ? [NSString stringWithUTF8String:artist_c] : nil;
    NSString *album = album_c ? [NSString stringWithUTF8String:album_c] : nil;
    NSString *coverPath = cover_path_c ? [NSString stringWithUTF8String:cover_path_c] : nil;

    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gAvPlayer || !gAvCurrentItem) return;

        audion_clear_next_state_locked_main();

        NSURL *nsUrl = [NSURL URLWithString:urlStr];
        if (!nsUrl) return;

        AVURLAsset *asset = audion_make_avurl_asset(nsUrl, headersJson ? headersJson.UTF8String : NULL);
        AVPlayerItem *nextItem = [AVPlayerItem playerItemWithAsset:asset];
        if (!nextItem) return;

        gAvNextItem = nextItem;
        gAvNextTrackId = track_id;
        gAvNextTitle = title;
        gAvNextArtist = artist;
        gAvNextAlbum = album;
        gAvNextDuration = duration_secs > 0.0 ? duration_secs : 0.0;
        gAvNextCoverPath = coverPath;

        audion_ensure_status_observer();
        gAvNextStatusObserved = YES;
        [nextItem addObserver:gAvStatusObserverObj
                   forKeyPath:@"status"
                      options:NSKeyValueObservingOptionNew
                      context:kAudionNextItemStatusContext];
        gAvNextFailObserver = [[NSNotificationCenter defaultCenter]
            addObserverForName:AVPlayerItemFailedToPlayToEndTimeNotification
                        object:nextItem
                         queue:[NSOperationQueue mainQueue]
                    usingBlock:^(NSNotification * _Nonnull note) {
                (void)note;
                if (nextItem == gAvNextItem) {
                    NSLog(@"[Audion iOS] Preloaded next AVPlayerItem failed to play to end");
                    audion_clear_next_state_locked_main();
                }
            }];

        if (gAvNextItem == nextItem) {
            [gAvPlayer insertItem:nextItem afterItem:gAvCurrentItem];
        }
    });
}

void audion_ios_avplayer_set_next_cover(int64_t track_id, const char *cover_path_c) {
    if (!cover_path_c || track_id == 0) return;
    NSString *coverPath = [NSString stringWithUTF8String:cover_path_c];
    if (!coverPath || coverPath.length == 0) return;

    dispatch_async(dispatch_get_main_queue(), ^{
        if (gAvNextTrackId == track_id) {
            gAvNextCoverPath = coverPath;
        }
    });
}

void audion_ios_avplayer_clear_next(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        audion_clear_next_state_locked_main();
    });
}

void audion_ios_avplayer_pause(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        gAvShouldBePlaying = NO;
        if (!gAvPlayer) return;
        [gAvPlayer pause];
        double pos = CMTimeGetSeconds(gAvPlayer.currentTime);
        if (!isfinite(pos) || pos < 0.0) pos = gAvCachedPos;
        audion_update_cached_state(pos, gAvCachedDur, 0);
        audion_ios_avplayer_event(3, pos, gAvCachedDur, "paused");
    });
}

void audion_ios_avplayer_resume(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gAvPlayer || !gAvPlayer.currentItem) {
            gAvShouldBePlaying = NO;
            audion_update_cached_state(gAvCachedPos, gAvCachedDur, 0);
            audion_ios_avplayer_event(3, gAvCachedPos, gAvCachedDur, "paused");
            return;
        }
        if (gAvPlayer.currentItem.status == AVPlayerItemStatusFailed) {
            NSError *err = gAvPlayer.currentItem.error;
            const char *msg = err ? err.localizedDescription.UTF8String : "AVPlayer item failed to resume";
            gAvShouldBePlaying = NO;
            audion_update_cached_state(gAvCachedPos, gAvCachedDur, 0);
            audion_ios_avplayer_event(2, gAvCachedPos, gAvCachedDur, msg);
            return;
        }
        gAvShouldBePlaying = YES;
        audion_configure_and_activate_session();
        [gAvPlayer play];
        double pos = CMTimeGetSeconds(gAvPlayer.currentTime);
        if (!isfinite(pos) || pos < 0.0) pos = gAvCachedPos;
        audion_update_cached_state(pos, gAvCachedDur, 1);
        audion_ios_avplayer_event(3, pos, gAvCachedDur, "playing");
    });
}

void audion_ios_avplayer_stop(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        gAvShouldBePlaying = NO;
        gAvSessionSeq += 1;
        audion_cleanup_avplayer_locked_main();
    });
}

void audion_ios_avplayer_seek(double secs) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gAvPlayer) return;
        double clamped = fmax(0.0, secs);
        CMTime target = CMTimeMakeWithSeconds(clamped, NSEC_PER_SEC);
        [gAvPlayer seekToTime:target toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
        audion_update_cached_state(clamped, gAvCachedDur, gAvPlayer.rate > 0.01f ? 1 : 0);
    });
}

void audion_ios_avplayer_set_volume(double volume) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gAvPlayer) return;
        gAvPlayer.volume = (float)fmax(0.0, fmin(1.0, volume));
    });
}

void audion_ios_avplayer_get_state(double *out_pos, double *out_dur, int32_t *out_playing) {
    audion_ensure_state_lock();
    [gAvStateLock lock];
    if (out_pos) *out_pos = gAvCachedPos;
    if (out_dur) *out_dur = gAvCachedDur;
    if (out_playing) *out_playing = gAvCachedPlaying;
    [gAvStateLock unlock];
}

void audion_ios_now_playing_set_metadata(
    const char *title_c,
    const char *artist_c,
    const char *album_c,
    double duration_secs,
    const char *cover_path_c
) {
    NSString *title = title_c ? [NSString stringWithUTF8String:title_c] : @"";
    NSString *artist = artist_c ? [NSString stringWithUTF8String:artist_c] : nil;
    NSString *album = album_c ? [NSString stringWithUTF8String:album_c] : nil;
    NSString *coverPath = cover_path_c ? [NSString stringWithUTF8String:cover_path_c] : nil;

    dispatch_async(dispatch_get_main_queue(), ^{
        MPNowPlayingInfoCenter *center = [MPNowPlayingInfoCenter defaultCenter];
        NSMutableDictionary *prev = center.nowPlayingInfo
            ? [center.nowPlayingInfo mutableCopy]
            : [NSMutableDictionary dictionary];

        NSString *prevTitle = prev[MPMediaItemPropertyTitle];
        NSString *prevArtist = prev[MPMediaItemPropertyArtist];
        NSString *prevAlbum = prev[MPMediaItemPropertyAlbumTitle];
        NSNumber *prevDur = prev[MPMediaItemPropertyPlaybackDuration];
        BOOL titleChanged = (title && (!prevTitle || ![prevTitle isEqualToString:title]));
        BOOL artistChanged = (artist && artist.length > 0)
            ? (!prevArtist || ![prevArtist isEqualToString:artist])
            : (prevArtist != nil);
        BOOL albumChanged = (album && album.length > 0)
            ? (!prevAlbum || ![prevAlbum isEqualToString:album])
            : (prevAlbum != nil);
        BOOL durChanged = (duration_secs > 0.0 && prevDur)
            ? (fabs(prevDur.doubleValue - duration_secs) > 0.5)
            : NO;
        BOOL trackChanged = titleChanged || artistChanged || albumChanged || durChanged;

        NSMutableDictionary *info = trackChanged ? [NSMutableDictionary dictionary] : prev;

        if (title) {
            info[MPMediaItemPropertyTitle] = title;
        }
        if (artist && artist.length > 0) {
            info[MPMediaItemPropertyArtist] = artist;
        } else {
            [info removeObjectForKey:MPMediaItemPropertyArtist];
        }
        if (album && album.length > 0) {
            info[MPMediaItemPropertyAlbumTitle] = album;
        } else {
            [info removeObjectForKey:MPMediaItemPropertyAlbumTitle];
        }
        if (duration_secs > 0.0) {
            info[MPMediaItemPropertyPlaybackDuration] = @(duration_secs);
            gAvLastCenterDur = duration_secs;
        } else {
            [info removeObjectForKey:MPMediaItemPropertyPlaybackDuration];
        }

        if (trackChanged) {
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @(0.0);
        }
        if (!info[MPNowPlayingInfoPropertyPlaybackRate]) {
            info[MPNowPlayingInfoPropertyPlaybackRate] = (gAvShouldBePlaying || gAvCachedPlaying) ? @(1.0) : @(0.0);
        }

        if (coverPath && coverPath.length > 0 && ![coverPath hasPrefix:@"http://"] && ![coverPath hasPrefix:@"https://"]) {
            UIImage *image = [UIImage imageWithContentsOfFile:coverPath];
            if (image) {
                MPMediaItemArtwork *artwork = [[MPMediaItemArtwork alloc] initWithBoundsSize:image.size
                                                                              requestHandler:^UIImage * _Nonnull(CGSize size) {
                    (void)size;
                    return image;
                }];
                info[MPMediaItemPropertyArtwork] = artwork;
            }
        } else {
            [info removeObjectForKey:MPMediaItemPropertyArtwork];
        }

        if (trackChanged) {
            // Brief nil reset forces iOS Lock Screen to invalidate cached track metadata immediately.
            center.nowPlayingInfo = nil;
        }
        center.nowPlayingInfo = info;
    });
}

void audion_ios_now_playing_set_playback(int32_t is_playing, double position_secs) {
    dispatch_async(dispatch_get_main_queue(), ^{
        gPlaybackActive = (is_playing != 0);
        MPNowPlayingInfoCenter *center = [MPNowPlayingInfoCenter defaultCenter];
        NSMutableDictionary *info = center.nowPlayingInfo
            ? [center.nowPlayingInfo mutableCopy]
            : [NSMutableDictionary dictionary];

        info[MPNowPlayingInfoPropertyPlaybackRate] = is_playing ? @(1.0) : @(0.0);
        if (position_secs >= 0.0) {
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @(position_secs);
        }

        center.nowPlayingInfo = info;
    });
}
