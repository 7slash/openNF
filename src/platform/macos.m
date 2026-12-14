// System frameworks only. Each scan operation runs on a worker without a
// guaranteed autorelease pool. AppKit UI is restricted to the main thread.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <sys/xattr.h>

static NSURL *fileURL(const char *path, BOOL directory) {
    return [NSURL fileURLWithFileSystemRepresentation:path isDirectory:directory relativeToURL:nil];
}

// The caller owns the duplicated UTF-8 string. A negative label means error.
typedef struct { char *text; int label; } FinderResult;

static FinderResult failure(NSString *message) {
    return (FinderResult){strdup((message ?: @"Could not access Finder metadata.").UTF8String), -1};
}

static NSDictionary *finderValues(NSURL *url, NSError **error) {
    return [url resourceValuesForKeys:@[NSURLTagNamesKey, NSURLLabelNumberKey] error:error];
}

static FinderResult readTags(NSURL *url) {
    NSError *error = nil;
    NSDictionary *values = finderValues(url, &error);
    if (!values) return failure(error.localizedDescription);
    NSString *names = [values[NSURLTagNamesKey] componentsJoinedByString:@", "] ?: @"";
    return (FinderResult){strdup(names.UTF8String), [values[NSURLLabelNumberKey] intValue]};
}

FinderResult opennf_finder_tags(const char *path) {
    // Most untagged files on recent macOS have either no attributes or
    // only provenance. Any other names, a longer list or an error fall
    // through to Foundation, including legacy FinderInfo-only labels.
    static const char provenance[] = "com.apple.provenance";
    char names[sizeof(provenance)];
    ssize_t length = listxattr(path, names, sizeof(names), XATTR_NOFOLLOW);
    if (length == 0 || (length == sizeof(names) && !memcmp(names, provenance, sizeof(names)))) {
        return (FinderResult){strdup(""), 0};
    }
    @autoreleasepool {
        return readTags(fileURL(path, NO));
    }
}

FinderResult opennf_set_finder_tags(int fd, const char *tags, int label) {
    @autoreleasepool {
        // NSURL's public setters preserve Finder's tag representation.
        // Verify the object reference against the still-open file before
        // setting either property, since the pathname may have been reused.
        struct stat opened, resolved;
        char path[PATH_MAX];
        if (fstat(fd, &opened) || fcntl(fd, F_GETPATH, path) ||
            !(S_ISREG(opened.st_mode) || S_ISDIR(opened.st_mode))) {
            return failure(@"Cannot identify the original file.");
        }
        NSURL *ref = fileURL(path, S_ISDIR(opened.st_mode)).fileReferenceURL;
        const char *resolvedPath = ref.fileSystemRepresentation;
        if (!ref.isFileReferenceURL || !resolvedPath || lstat(resolvedPath, &resolved) ||
            opened.st_dev != resolved.st_dev || opened.st_ino != resolved.st_ino) {
            return failure(@"Cannot confirm the original file. Refresh the catalog and try again.");
        }
        NSError *error = nil;
        NSDictionary *current = finderValues(ref, &error);
        if (!current) return failure(error.localizedDescription);
        // Commas are separators in the app. Do not silently split an existing
        // Finder tag that the text editor cannot represent unambiguously.
        for (NSString *name in current[NSURLTagNamesKey]) {
            if ([name containsString:@","] || [name rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound)
                return failure(@"This item contains a tag that must be edited in Finder.");
        }
        NSArray *names = *tags ? [[NSString stringWithUTF8String:tags] componentsSeparatedByString:@","] : @[];
        if (![names isEqual:(current[NSURLTagNamesKey] ?: @[])] &&
            ![ref setResourceValue:names forKey:NSURLTagNamesKey error:&error]) {
            return failure(error.localizedDescription);
        }
        // Setting names can change the legacy label automatically. Set the
        // requested color last and read back the actual values from disk.
        [ref removeAllCachedResourceValues];
        NSNumber *actual = nil;
        if (![ref getResourceValue:&actual forKey:NSURLLabelNumberKey error:&error] ||
            (actual.intValue != label && ![ref setResourceValue:@(label) forKey:NSURLLabelNumberKey error:&error])) {
            return failure([NSString stringWithFormat:@"Check the tags in Finder. Changing the color failed. %@",
                            error.localizedDescription ?: @""]);
        }
        [ref removeAllCachedResourceValues];
        return readTags(ref);
    }
}

static CGImageRef copyFirstPage(NSURL *file, unsigned edge, size_t *pages) {
    CGPDFDocumentRef doc = CGPDFDocumentCreateWithURL((__bridge CFURLRef)file);
    if (!doc) return NULL;
    CGPDFPageRef page = CGPDFDocumentIsUnlocked(doc) ? CGPDFDocumentGetPage(doc, 1) : NULL;
    CGImageRef result = NULL;
    if (page) {
        *pages = CGPDFDocumentGetNumberOfPages(doc);
        CGRect crop = CGPDFPageGetBoxRect(page, kCGPDFCropBox);
        double w = CGRectGetWidth(crop), h = CGRectGetHeight(crop);
        if (isfinite(w) && isfinite(h) && w > 0 && h > 0) {
            size_t width = MAX(1, round((w / MAX(w, h)) * edge));
            size_t height = MAX(1, round((h / MAX(w, h)) * edge));
            if (CGPDFPageGetRotationAngle(page) % 180) {
                size_t swap = width;
                width = height;
                height = swap;
            }
            CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
            CGContextRef ctx = CGBitmapContextCreate(NULL, width, height, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
            CGColorSpaceRelease(rgb);
            if (ctx) {
                CGRect bounds = CGRectMake(0, 0, width, height);
                CGContextSetRGBFillColor(ctx, 1, 1, 1, 1);
                CGContextFillRect(ctx, bounds);
                CGContextConcatCTM(ctx, CGPDFPageGetDrawingTransform(page, kCGPDFCropBox, bounds, 0, true));
                CGContextDrawPDFPage(ctx, page);
                result = CGBitmapContextCreateImage(ctx);
                CGContextRelease(ctx);
            }
        }
    }
    CGPDFDocumentRelease(doc);
    return result;
}

static CGImageRef copyVideoFrame(NSURL *file, unsigned edge) {
    // Never resolve external references in a movie while building the catalog.
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:file options:@{
        AVURLAssetReferenceRestrictionsKey: @(AVAssetReferenceRestrictionForbidAll)
    }];
    // Duration lookup and both decode attempts share a single time budget.
    // A slow lookup must leave time to try the opening frame.
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC);
    dispatch_semaphore_t loaded = dispatch_semaphore_create(0);
    [asset loadValuesAsynchronouslyForKeys:@[@"duration"] completionHandler:^{
        dispatch_semaphore_signal(loaded);
    }];
    CMTime target = kCMTimeZero;
    if (!dispatch_semaphore_wait(loaded, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC)) &&
        [asset statusOfValueForKey:@"duration" error:nil] == AVKeyValueStatusLoaded) {
        CMTime duration = asset.duration;
        if (CMTIME_IS_NUMERIC(duration) && duration.timescale > 0 &&
            CMTimeCompare(duration, CMTimeMake(2, 1)) >= 0) {
            target = CMTimeMultiplyByRatio(duration, 1, 5);
        }
    }
    AVAssetImageGenerator *generator = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
    generator.maximumSize = CGSizeMake(edge, edge);
    generator.appliesPreferredTrackTransform = YES;
    // AVFoundation's default infinite tolerance can select a black opening
    // keyframe even when the requested time is well into the movie.
    for (;;) {
        bool interior = CMTIME_IS_NUMERIC(target) && target.value > 0;
        CMTime tolerance = interior ? CMTimeMake(1, 4) : kCMTimePositiveInfinity;
        generator.requestedTimeToleranceBefore = tolerance;
        generator.requestedTimeToleranceAfter = tolerance;
        dispatch_semaphore_t ready = dispatch_semaphore_create(0);
        __block id frame = nil;
        // Only block-owned state can be accessed after a timeout.
        [generator generateCGImagesAsynchronouslyForTimes:@[[NSValue valueWithCMTime:target]]
            completionHandler:^(CMTime __unused requested, CGImageRef image, CMTime __unused actual,
                                AVAssetImageGeneratorResult status, NSError *__unused error) {
                if (image && status == AVAssetImageGeneratorSucceeded) frame = (__bridge id)image;
                dispatch_semaphore_signal(ready);
            }];
        if (dispatch_semaphore_wait(ready, deadline)) {
            [generator cancelAllCGImageGeneration];
            [asset cancelLoading];
            return NULL;
        }
        if (frame || !interior) return (__bridge_retained CGImageRef)frame;
        target = kCMTimeZero;
    }
}

// Callback is synchronous and the bytes are borrowed until it returns. Let the
// same Rust code handle exclusive creation and removal of partial JPEG files.
typedef void (*ReceiveJPEG)(void *context, const void *bytes, size_t length);

static void sendJPEG(CGImageRef image, void *context, ReceiveJPEG receive) {
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)data, CFSTR("public.jpeg"), 1, NULL);
    if (!dest) return;
    NSDictionary *options = @{(__bridge NSString *)kCGImageDestinationLossyCompressionQuality: @0.85};
    CGImageDestinationAddImage(dest, image, (__bridge CFDictionaryRef)options);
    if (CGImageDestinationFinalize(dest) && data.length) receive(context, data.bytes, data.length);
    CFRelease(dest);
}

// The Rust decoder has preflighted this same buffer. Require both readers
// to agree on the source before asking ImageIO to decompress any pixels.
static CGImageRef copyJPEGPreview(CGImageSourceRef source, unsigned width, unsigned height,
                                  unsigned orientation, unsigned edge) {
    CFStringRef type = CGImageSourceGetType(source);
    if (!type || !CFEqual(type, CFSTR("public.jpeg"))) return NULL;
    NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
    NSNumber *rotation = props[(__bridge NSString *)kCGImagePropertyOrientation] ?: @1;
    if (rotation.unsignedIntValue != orientation ||
        [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntValue] != width ||
        [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntValue] != height)
        return NULL;

    // Scale the original, never substitute a small embedded thumbnail.
    NSDictionary *resize = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(edge)
    };
    CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)resize);
    if (!image) return NULL;
    if (MAX(CGImageGetWidth(image), CGImageGetHeight(image)) != edge ||
        CGImageSourceGetStatusAtIndex(source, 0) != kCGImageStatusComplete) {
        CGImageRelease(image);
        return NULL;
    }
    return image;
}

void opennf_jpeg_thumbnail(const void *bytes, size_t length, unsigned width, unsigned height,
                           unsigned orientation, unsigned edge, void *context, ReceiveJPEG receive) {
    @autoreleasepool {
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
        if (!data) return;
        NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCache: @NO};
        CGImageSourceRef source = CGImageSourceCreateWithData(data, (__bridge CFDictionaryRef)options);
        CFRelease(data);
        if (!source) return;
        CGImageRef image = copyJPEGPreview(source, width, height, orientation, edge);
        CFRelease(source);
        if (!image) return;
        sendJPEG(image, context, receive);
        CGImageRelease(image);
    }
}

void opennf_encode_rgb(const void *pixels, unsigned width, unsigned height,
                       void *context, ReceiveJPEG receive) {
    @autoreleasepool {
        size_t stride = (size_t)width * 3;
        CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, pixels, stride * height, NULL);
        if (!provider) return;
        CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
        CGImageRef image = CGImageCreate(width, height, 8, 24, stride, rgb, (CGBitmapInfo)kCGImageAlphaNone,
                                         provider, NULL, false, kCGRenderingIntentDefault);
        CGColorSpaceRelease(rgb);
        CGDataProviderRelease(provider);
        if (image) {
            sendJPEG(image, context, receive);
            CGImageRelease(image);
        }
    }
}

size_t opennf_thumbnail(const char *path, bool pdf, unsigned edge, void *context, ReceiveJPEG receive) {
    @autoreleasepool {
        NSURL *url = fileURL(path, NO);
        if (!url) return 0;
        size_t pages = 0;
        CGImageRef image = pdf ? copyFirstPage(url, edge, &pages) : copyVideoFrame(url, edge);
        if (!image) return pages;
        sendJPEG(image, context, receive);
        CGImageRelease(image);
        return pages;
    }
}

typedef void (*OpenResult)(void *context, bool opened, const char *error);

static void openDocument(NSURL *file, NSURL *app, void *context, OpenResult complete) {
    if (!app.isFileURL) {
        complete(context, false, "Choose an installed application.");
        return;
    }
    // Resolve the original object again after the picker. If the file was
    // removed, the old pathname may already belong to something else.
    NSURL *document = file.filePathURL;
    if (!document) {
        complete(context, false, "The original is no longer available. Refresh the catalog.");
        return;
    }
    [NSWorkspace.sharedWorkspace openURLs:@[document] withApplicationAtURL:app
        configuration:NSWorkspaceOpenConfiguration.configuration
        completionHandler:^(NSRunningApplication *running, NSError *error) {
            if (running) complete(context, true, NULL);
            else complete(context, false, (error.localizedDescription ?: @"The application did not open.").UTF8String);
        }];
}

static void pickApplication(NSWindow *window, NSURL *file, void *context, OpenResult complete) {
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    if (!panel) {
        complete(context, false, "Unable to open the application picker.");
        return;
    }
    panel.title = @"Open With";
    panel.message = [NSString stringWithFormat:@"Choose an application to open “%@”.", file.lastPathComponent];
    panel.prompt = @"Open";
    panel.directoryURL = [NSURL fileURLWithPath:@"/Applications" isDirectory:YES];
    panel.canChooseDirectories = NO;
    panel.canChooseFiles = YES;
    panel.allowedContentTypes = @[UTTypeApplicationBundle];
    [panel beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
        if (response == NSModalResponseOK && panel.URL) openDocument(file, panel.URL, context, complete);
        else complete(context, false, NULL);
    }];
}

void opennf_open_with(const char *path, void *context, OpenResult complete) {
    @autoreleasepool {
        NSURL *file = fileURL(path, NO).fileReferenceURL;
        if (!file.isFileReferenceURL) {
            complete(context, false, "Cannot identify this original for Open With.");
            return;
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            NSWindow *window = NSApp.keyWindow ?: NSApp.mainWindow;
            if (!window || window.attachedSheet || !file) {
                complete(context, false, "An active document window is required.");
                return;
            }
            if (@available(macOS 12.0, *)) {
                NSArray<NSURL *> *apps = [NSWorkspace.sharedWorkspace URLsForApplicationsToOpenURL:file];
                if (apps.count) {
                    NSAlert *alert = [NSAlert new];
                    alert.messageText = [NSString stringWithFormat:@"Open “%@” with", file.lastPathComponent];
                    NSPopUpButton *choices = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0, 0, 300, 26) pullsDown:NO];
                    choices.autoenablesItems = NO;
                    for (NSURL *app in apps) {
                        NSString *name = [NSFileManager.defaultManager displayNameAtPath:app.path];
                        NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:name action:NULL keyEquivalent:@""];
                        item.toolTip = app.path;
                        item.representedObject = app;
                        [choices.menu addItem:item];
                    }
                    [choices selectItemAtIndex:0];
                    alert.accessoryView = choices;
                    [alert addButtonWithTitle:@"Open"];
                    [alert addButtonWithTitle:@"Cancel"];
                    [alert addButtonWithTitle:@"Other…"];
                    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
                        if (response == NSAlertFirstButtonReturn)
                            openDocument(file, choices.selectedItem.representedObject, context, complete);
                        else if (response == NSAlertThirdButtonReturn)
                            pickApplication(window, file, context, complete);
                        else complete(context, false, NULL);
                    }];
                    return;
                }
            }
            pickApplication(window, file, context, complete);
        });
    }
}

// One observer pair for the process lifetime. The callback is a static Rust
// function, never a pointer to a particular workspace or window.
void opennf_watch_volumes(void (*notify)(const char *path, bool mounted)) {
    @autoreleasepool {
        NSNotificationCenter *center = NSWorkspace.sharedWorkspace.notificationCenter;
        for (NSNotificationName name in @[NSWorkspaceDidUnmountNotification, NSWorkspaceDidMountNotification]) {
            [center addObserverForName:name object:nil queue:NSOperationQueue.mainQueue
                usingBlock:^(NSNotification *event) {
                    NSURL *url = event.userInfo[NSWorkspaceVolumeURLKey];
                    if (url.isFileURL && url.fileSystemRepresentation) {
                        notify(url.fileSystemRepresentation, [event.name isEqualToString:NSWorkspaceDidMountNotification]);
                    }
                }];
        }
    }
}
