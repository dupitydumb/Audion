#import <UIKit/UIKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <Foundation/Foundation.h>

typedef void (*AudionFolderPickCallback)(void *context, const char *path);

static NSString *const kAudionIosFolderBookmarksKey = @"audion_ios_folder_bookmarks";

static UIViewController *audion_top_view_controller(void) {
    UIWindow *keyWindow = nil;
    if (@available(iOS 13.0, *)) {
        for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
            if (scene.activationState == UISceneActivationStateForegroundActive &&
                [scene isKindOfClass:[UIWindowScene class]]) {
                UIWindowScene *ws = (UIWindowScene *)scene;
                for (UIWindow *w in ws.windows) {
                    if (w.isKeyWindow) {
                        keyWindow = w;
                        break;
                    }
                }
                if (!keyWindow) {
                    keyWindow = ws.windows.firstObject;
                }
                if (keyWindow) break;
            }
        }
    }
    if (!keyWindow) {
        keyWindow = [UIApplication sharedApplication].keyWindow;
    }

    UIViewController *vc = keyWindow.rootViewController;
    while (vc.presentedViewController) {
        vc = vc.presentedViewController;
    }
    return vc;
}

static void audion_save_folder_bookmark(NSURL *url) {
    NSError *err = nil;
    NSData *bookmark = [url bookmarkDataWithOptions:0
                     includingResourceValuesForKeys:nil
                                      relativeToURL:nil
                                              error:&err];
    if (!bookmark || err) {
        NSLog(@"[Audion iOS] Failed to create security-scoped bookmark for %@: %@", url.path, err);
        return;
    }

    NSUserDefaults *defaults = [NSUserDefaults standardUserDefaults];
    NSDictionary *existing = [defaults dictionaryForKey:kAudionIosFolderBookmarksKey];
    NSMutableDictionary *updated = existing ? [existing mutableCopy] : [NSMutableDictionary dictionary];
    if (url.path) {
        updated[url.path] = bookmark;
        [defaults setObject:updated forKey:kAudionIosFolderBookmarksKey];
        [defaults synchronize];
    }
}

@interface AudionFolderPickerDelegate : NSObject <UIDocumentPickerDelegate, UIAdaptivePresentationControllerDelegate>
@property (nonatomic, assign) void *context;
@property (nonatomic, assign) AudionFolderPickCallback callback;
@property (nonatomic, assign) BOOL completed;
@end

static AudionFolderPickerDelegate *gActiveFolderPicker = nil;

@implementation AudionFolderPickerDelegate

- (void)finishWithPath:(const char *)path {
    if (self.completed) return;
    self.completed = YES;
    AudionFolderPickCallback cb = self.callback;
    void *ctx = self.context;
    gActiveFolderPicker = nil;
    if (cb) {
        cb(ctx, path);
    }
}

- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    (void)controller;
    NSURL *url = urls.firstObject;
    if (!url) {
        [self finishWithPath:NULL];
        return;
    }

    BOOL accessed = [url startAccessingSecurityScopedResource];
    if (!accessed) {
        NSLog(@"[Audion iOS] startAccessingSecurityScopedResource returned NO for %@", url.path);
    }
    audion_save_folder_bookmark(url);

    const char *cPath = url.path ? [url.path UTF8String] : NULL;
    [self finishWithPath:cPath];
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)controller {
    (void)controller;
    [self finishWithPath:NULL];
}

- (void)presentationControllerDidDismiss:(UIPresentationController *)presentationController {
    (void)presentationController;
    [self finishWithPath:NULL];
}

@end

void audion_ios_pick_folder(void *context, AudionFolderPickCallback callback) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gActiveFolderPicker != nil) {
            if (callback) callback(context, NULL);
            return;
        }

        UIViewController *presenter = audion_top_view_controller();
        if (!presenter) {
            NSLog(@"[Audion iOS] Cannot present folder picker: no root view controller");
            if (callback) callback(context, NULL);
            return;
        }

        if (@available(iOS 14.0, *)) {
            UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
                initForOpeningContentTypes:@[UTTypeFolder]];
            picker.allowsMultipleSelection = NO;

            AudionFolderPickerDelegate *delegate = [[AudionFolderPickerDelegate alloc] init];
            delegate.context = context;
            delegate.callback = callback;
            delegate.completed = NO;
            gActiveFolderPicker = delegate;

            picker.delegate = delegate;
            picker.presentationController.delegate = delegate;
            picker.modalPresentationStyle = UIModalPresentationFormSheet;

            [presenter presentViewController:picker animated:YES completion:nil];
        } else {
            NSLog(@"[Audion iOS] Folder picker requires iOS 14+");
            if (callback) callback(context, NULL);
        }
    });
}

void audion_ios_restore_folder_bookmarks(void) {
    NSUserDefaults *defaults = [NSUserDefaults standardUserDefaults];
    NSDictionary *saved = [defaults dictionaryForKey:kAudionIosFolderBookmarksKey];
    if (!saved || saved.count == 0) return;

    NSMutableDictionary *updated = [saved mutableCopy];
    BOOL changed = NO;

    for (NSString *path in [saved allKeys]) {
        NSData *bookmarkData = saved[path];
        if (![bookmarkData isKindOfClass:[NSData class]]) continue;

        BOOL isStale = NO;
        NSError *err = nil;
        NSURL *url = [NSURL URLByResolvingBookmarkData:bookmarkData
                                              options:0
                                        relativeToURL:nil
                                  bookmarkDataIsStale:&isStale
                                                error:&err];
        if (!url || err) {
            NSLog(@"[Audion iOS] Failed to resolve folder bookmark for %@: %@", path, err);
            continue;
        }

        if (![url startAccessingSecurityScopedResource]) {
            NSLog(@"[Audion iOS] Failed to start security-scoped access for %@", url.path);
        }

        if (isStale) {
            NSError *refreshErr = nil;
            NSData *fresh = [url bookmarkDataWithOptions:0
                          includingResourceValuesForKeys:nil
                                           relativeToURL:nil
                                                   error:&refreshErr];
            if (fresh && !refreshErr) {
                updated[path] = fresh;
                changed = YES;
            }
        }
    }

    if (changed) {
        [defaults setObject:updated forKey:kAudionIosFolderBookmarksKey];
        [defaults synchronize];
    }
}

void audion_ios_release_folder_bookmark(const char *path_c) {
    if (!path_c) return;
    NSString *path = [NSString stringWithUTF8String:path_c];
    if (!path) return;

    NSUserDefaults *defaults = [NSUserDefaults standardUserDefaults];
    NSDictionary *saved = [defaults dictionaryForKey:kAudionIosFolderBookmarksKey];
    if (!saved || !saved[path]) return;

    NSMutableDictionary *updated = [saved mutableCopy];
    [updated removeObjectForKey:path];
    [defaults setObject:updated forKey:kAudionIosFolderBookmarksKey];
    [defaults synchronize];
}
