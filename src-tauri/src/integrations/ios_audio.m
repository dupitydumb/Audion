#import <AVFoundation/AVFoundation.h>
#import <MediaPlayer/MediaPlayer.h>
#import <UIKit/UIKit.h>
#import <Foundation/Foundation.h>

// Implemented in Rust (src/integrations/ios_audio.rs)
extern void audion_ios_remote_event(int32_t kind, double position_secs);
extern void audion_ios_interruption_event(int32_t kind);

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

void audion_ios_audio_activate(void) {
    audion_configure_and_activate_session();
}

void audion_ios_audio_init(void) {
    audion_configure_and_activate_session();

    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        NSNotificationCenter *center = [NSNotificationCenter defaultCenter];

        [center addObserverForName:AVAudioSessionInterruptionNotification
                            object:[AVAudioSession sharedInstance]
                             queue:nil
                        usingBlock:^(NSNotification * _Nonnull note) {
            NSDictionary *info = note.userInfo;
            NSNumber *typeNum = info[AVAudioSessionInterruptionTypeKey];
            if (!typeNum) return;

            AVAudioSessionInterruptionType type = (AVAudioSessionInterruptionType)[typeNum unsignedIntegerValue];
            if (type == AVAudioSessionInterruptionTypeBegan) {
                audion_ios_interruption_event(1); // pause
            } else if (type == AVAudioSessionInterruptionTypeEnded) {
                audion_configure_and_activate_session();
                NSNumber *optNum = info[AVAudioSessionInterruptionOptionKey];
                AVAudioSessionInterruptionOptions opts = optNum ? (AVAudioSessionInterruptionOptions)[optNum unsignedIntegerValue] : 0;
                if (opts & AVAudioSessionInterruptionOptionShouldResume) {
                    audion_ios_interruption_event(2); // resume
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
        NSMutableDictionary *info = center.nowPlayingInfo
            ? [center.nowPlayingInfo mutableCopy]
            : [NSMutableDictionary dictionary];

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
        } else {
            [info removeObjectForKey:MPMediaItemPropertyPlaybackDuration];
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

        center.nowPlayingInfo = info;
    });
}

void audion_ios_now_playing_set_playback(int32_t is_playing, double position_secs) {
    dispatch_async(dispatch_get_main_queue(), ^{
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
