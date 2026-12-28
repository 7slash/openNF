// System frameworks only. Each scan operation runs on a worker without a
// guaranteed autorelease pool. AppKit UI is restricted to the main thread.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <QuickLookThumbnailing/QuickLookThumbnailing.h>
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

// Read only the comment attached to this item. Mounted archives may have
// neither Spotlight indexing nor a Finder desktop database. Never ask Finder
// to open the volume and never parse a parent folder's .DS_Store.
char *opennf_finder_comment(const char *path) {
    static const char key[] = "com.apple.metadata:kMDItemFinderComment";
    ssize_t size = getxattr(path, key, NULL, 0, 0, XATTR_NOFOLLOW);
    if (size <= 0 || size > 64 * 1024) return NULL;
    @autoreleasepool {
        NSMutableData *data = [NSMutableData dataWithLength:(NSUInteger)size];
        if (getxattr(path, key, data.mutableBytes, data.length, 0, XATTR_NOFOLLOW) != size) return NULL;
        id value = [NSPropertyListSerialization propertyListWithData:data
                    options:NSPropertyListImmutable format:NULL error:NULL];
        if (![value isKindOfClass:NSString.class]) return NULL;
        const char *text = [value UTF8String];
        return text && *text ? strdup(text) : NULL;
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
// same Rust code handle exclusive creation and removal of partial preview files.
typedef void (*ReceiveImage)(void *context, const void *bytes, size_t length);

static void sendImage(CGImageRef image, bool png, void *context, ReceiveImage receive) {
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)data, png ? CFSTR("public.png") : CFSTR("public.jpeg"), 1, NULL);
    if (!dest) return;
    NSDictionary *options = png ? nil : @{(__bridge NSString *)kCGImageDestinationLossyCompressionQuality: @0.85};
    CGImageDestinationAddImage(dest, image, (__bridge CFDictionaryRef)options);
    if (CGImageDestinationFinalize(dest) && data.length) receive(context, data.bytes, data.length);
    CFRelease(dest);
}

// Finder providers can return transparent, wide-color or grayscale images.
// Composite onto paper before JPEG encoding, especially for line drawings.
static void sendPreview(CGImageRef image, unsigned edge, void *context, ReceiveImage receive) {
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h || w > 32768 || h > 32768 || w * h > 128 * 1024 * 1024) return;
    if (MAX(w, h) > edge) {
        double scale = (double)edge / MAX(w, h);
        w = MAX(1, round(w * scale));
        h = MAX(1, round(h * scale));
    }
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, w, h, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
    CGColorSpaceRelease(rgb);
    if (!ctx) return;
    CGRect bounds = CGRectMake(0, 0, w, h);
    CGContextSetRGBFillColor(ctx, 1, 1, 1, 1);
    CGContextFillRect(ctx, bounds);
    CGContextDrawImage(ctx, bounds, image);
    CGImageRef result = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (result) {
        sendImage(result, false, context, receive);
        CGImageRelease(result);
    }
}

typedef struct { unsigned width, height; } ImageSize;

// Use the primary image and apply its orientation for both saved previews
// and live viewing. Only the scanner can request an embedded thumbnail.
static CGImageRef copyPhoto(CGImageSourceRef source, unsigned edge, uint64_t maxPixels,
                            bool embedded, bool allowTiff, ImageSize *size) {
    size_t index = CGImageSourceGetPrimaryImageIndex(source);
    NSString *type = (__bridge NSString *)CGImageSourceGetType(source);
    // A TIFF-shaped sensor mosaic isn't a developed image.
    if (!type || (!allowTiff && [type isEqualToString:UTTypeTIFF.identifier]) ||
        index >= CGImageSourceGetCount(source)) return NULL;
    NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, index, NULL));
    uint64_t w = [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue];
    uint64_t h = [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue];
    if (!w || !h || w > 32768 || h > 32768 || w * h > 128 * 1024 * 1024) return NULL;
    if (w * h > maxPixels) edge = MIN(edge, (unsigned)sqrt(maxPixels));
    CFStringRef mode = embedded ? kCGImageSourceCreateThumbnailFromImageIfAbsent
                                : kCGImageSourceCreateThumbnailFromImageAlways;
    NSDictionary *resize = @{
        (__bridge NSString *)mode: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(MIN(edge, MAX(w, h)))
    };
    CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, index, (__bridge CFDictionaryRef)resize);
    if (!image) return NULL;
    if (CGImageSourceGetStatusAtIndex(source, index) != kCGImageStatusComplete) {
        CGImageRelease(image);
        return NULL;
    }
    if (size) {
        unsigned orientation = [props[(__bridge NSString *)kCGImagePropertyOrientation] unsignedIntValue];
        *size = orientation >= 5 && orientation <= 8 ? (ImageSize){h, w} : (ImageSize){w, h};
    }
    return image;
}

// Borrow the scanner's buffer for small photos. For large camera files use
// a URL so ImageIO can seek straight to the preview without buffering a RAW.
static CGImageSourceRef createPhotoSource(const char *path, const void *bytes, size_t length) {
    NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCache: @NO};
    if (bytes) {
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
        if (!data) return NULL;
        CGImageSourceRef source = CGImageSourceCreateWithData(data, (__bridge CFDictionaryRef)options);
        CFRelease(data);
        return source;
    }
    NSURL *url = fileURL(path, NO);
    return url ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)options) : NULL;
}

ImageSize opennf_image_thumbnail(const char *path, const void *bytes, size_t length,
                                 unsigned edge, bool embedded, void *context, ReceiveImage receive) {
    @autoreleasepool {
        CGImageSourceRef source = createPhotoSource(path, bytes, length);
        if (!source) return (ImageSize){0};
        ImageSize size = {0};
        CGImageRef image = copyPhoto(source, edge, UINT64_MAX, embedded, false, &size);
        if (image) {
            sendPreview(image, edge, context, receive);
            CGImageRelease(image);
        }
        CFRelease(source);
        return size;
    }
}

// Quick Look can also serve other installed apps' document types. Avoid
// sending every unrecognized extension or generic binary to the service.
bool opennf_content_type(const char *extension) {
    @autoreleasepool {
        UTType *type = [UTType typeWithFilenameExtension:[NSString stringWithUTF8String:extension]];
        return type.declared && [type conformsToType:UTTypeContent];
    }
}

void opennf_quick_look(const char *path, unsigned edge, void *context, ReceiveImage receive) {
    @autoreleasepool {
        NSURL *file = fileURL(path, NO);
        if (!file) return;
        QLThumbnailGenerationRequest *request = [[QLThumbnailGenerationRequest alloc]
            initWithFileAtURL:file size:CGSizeMake(edge, edge) scale:1
            representationTypes:QLThumbnailGenerationRequestRepresentationTypeThumbnail];
        QLThumbnailGenerator *generator = QLThumbnailGenerator.sharedGenerator;
        dispatch_semaphore_t ready = dispatch_semaphore_create(0);
        __block QLThumbnailRepresentation *result = nil;
        // A provider may respond after cancellation. Only the waiting worker
        // can access the borrowed context or call back into Rust.
        [generator generateBestRepresentationForRequest:request completionHandler:^(
            QLThumbnailRepresentation *thumbnail, NSError *__unused error) {
            if (thumbnail.type == QLThumbnailRepresentationTypeThumbnail) result = thumbnail;
            dispatch_semaphore_signal(ready);
        }];
        if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 4 * NSEC_PER_SEC))) {
            [generator cancelRequest:request];
            return;
        }
        if (result.CGImage) sendPreview(result.CGImage, edge, context, receive);
    }
}

// Keep the SVG and graphics context local to this worker. Supply bytes
// without a base URL and rasterize directly into the bounded output bitmap.
void opennf_svg_thumbnail(const void *bytes, size_t length, unsigned edge, void *context, ReceiveImage receive) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        Class svg = [NSImageRep imageRepClassForType:UTTypeSVG.identifier];
        if (!svg || [NSImageRep imageRepClassForData:data] != svg) return;
        NSImageRep *image = [[NSImage alloc] initWithData:data].representations.firstObject;
        if (![image isKindOfClass:svg]) return;
        NSSize size = image.size;
        if (!isfinite(size.width) || !isfinite(size.height) || size.width <= 0 || size.height <= 0) return;
        double longest = MAX(size.width, size.height);
        size_t w = MAX(1, round((size.width / longest) * edge));
        size_t h = MAX(1, round((size.height / longest) * edge));
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(NULL, w, h, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
        CGColorSpaceRelease(rgb);
        if (!ctx) return;
        CGRect bounds = CGRectMake(0, 0, w, h);
        CGContextSetRGBFillColor(ctx, 1, 1, 1, 1);
        CGContextFillRect(ctx, bounds);
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
        BOOL drawn = [image drawInRect:bounds];
        [NSGraphicsContext restoreGraphicsState];
        CGImageRef result = drawn ? CGBitmapContextCreateImage(ctx) : NULL;
        CGContextRelease(ctx);
        if (result) {
            sendImage(result, false, context, receive);
            CGImageRelease(result);
        }
    }
}

// Text and source trees can contain many thousands of tiny files. Typeset a
// bounded prefix locally instead of starting a Quick Look job for each one.
void opennf_text_thumbnail(const void *bytes, size_t length, unsigned edge, bool png, void *context, ReceiveImage receive) {
    @autoreleasepool {
        NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        if (!text.length) return;
        CTFontRef font = CTFontCreateUIFontForLanguage(kCTFontUIFontUserFixedPitch, 14, NULL);
        if (!font) return;
        NSAttributedString *string = [[NSAttributedString alloc] initWithString:text
            attributes:@{(__bridge NSString *)kCTFontAttributeName: (__bridge id)font}];
        CFRelease(font);
        CTFramesetterRef setter = CTFramesetterCreateWithAttributedString((__bridge CFAttributedStringRef)string);
        if (!setter) return;
        CGPathRef paper = CGPathCreateWithRect(CGRectMake(22, 22, 436, 556), NULL);
        CTFrameRef frame = CTFramesetterCreateFrame(setter, CFRangeMake(0, 0), paper, NULL);
        CGPathRelease(paper);
        CFRelease(setter);
        if (!frame) return;
        CGColorSpaceRef gray = CGColorSpaceCreateDeviceGray();
        CGContextRef ctx = CGBitmapContextCreate(NULL, edge * 4 / 5, edge, 8, 0, gray, (CGBitmapInfo)kCGImageAlphaNone);
        CGColorSpaceRelease(gray);
        if (ctx) {
            CGContextScaleCTM(ctx, edge / 600.0, edge / 600.0);
            CGContextSetGrayFillColor(ctx, 1, 1);
            CGContextFillRect(ctx, CGRectMake(0, 0, 480, 600));
            CGContextSetGrayFillColor(ctx, 0, 1);
            CTFrameDraw(frame, ctx);
            CGImageRef image = CGBitmapContextCreateImage(ctx);
            if (image) {
                sendImage(image, png, context, receive);
                CGImageRelease(image);
            }
            CGContextRelease(ctx);
        }
        CFRelease(frame);
    }
}

// The Rust decoder has preflighted this same buffer. Require both readers
// to agree on the source before asking ImageIO to decompress any pixels.
static CGImageRef copyJPEGPreview(CGImageSourceRef source, unsigned width, unsigned height,
                                  unsigned orientation, unsigned edge, bool embedded) {
    CFStringRef type = CGImageSourceGetType(source);
    if (!type || !CFEqual(type, CFSTR("public.jpeg"))) return NULL;
    NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
    NSNumber *rotation = props[(__bridge NSString *)kCGImagePropertyOrientation] ?: @1;
    if (rotation.unsignedIntValue != orientation ||
        [props[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntValue] != width ||
        [props[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntValue] != height)
        return NULL;

    CFStringRef mode = embedded ? kCGImageSourceCreateThumbnailFromImageIfAbsent
                                : kCGImageSourceCreateThumbnailFromImageAlways;
    NSDictionary *resize = @{
        (__bridge NSString *)mode: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(edge)
    };
    CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)resize);
    if (!image) return NULL;
    size_t longest = MAX(CGImageGetWidth(image), CGImageGetHeight(image));
    if (longest > edge || (!embedded && longest != edge) ||
        CGImageSourceGetStatusAtIndex(source, 0) != kCGImageStatusComplete) {
        CGImageRelease(image);
        return NULL;
    }
    return image;
}

static bool drawBGRA(CGImageRef image, void *pixels, unsigned w, unsigned h) {
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(pixels, w, h, 8, w * 4, rgb,
        kCGBitmapByteOrder32Little | (CGBitmapInfo)kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(rgb);
    if (!ctx) return false;
    CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), image);
    CGContextRelease(ctx);
    return true;
}

typedef uint8_t *(*AllocatePixels)(void *context, unsigned width, unsigned height);

bool opennf_decode_original(const char *path, bool allowTiff, unsigned edge, uint64_t maxPixels,
                            void *context, AllocatePixels allocate) {
    @autoreleasepool {
        CGImageSourceRef source = createPhotoSource(path, NULL, 0);
        if (!source) return false;
        CGImageRef image = copyPhoto(source, edge, maxPixels, false, allowTiff, NULL);
        CFRelease(source);
        if (!image) return false;
        size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
        bool ok = false;
        if (w && h && w <= edge && h <= edge && w * h <= maxPixels) {
            uint8_t *pixels = allocate(context, w, h);
            ok = pixels && drawBGRA(image, pixels, w, h);
            // GPUI expects straight alpha. Most photos are opaque.
            CGImageAlphaInfo alpha = CGImageGetAlphaInfo(image);
            if (ok && alpha != kCGImageAlphaNone && alpha != kCGImageAlphaNoneSkipFirst &&
                alpha != kCGImageAlphaNoneSkipLast) {
                for (size_t i = 0; i < w * h; ++i, pixels += 4) {
                    unsigned a = pixels[3];
                    if (!a || a == 255) continue;
                    for (int c = 0; c < 3; ++c)
                        pixels[c] = MIN(255, (pixels[c] * 255 + a / 2) / a);
                }
            }
        }
        CGImageRelease(image);
        return ok;
    }
}

// Saved JPEGs are already oriented. Downsample during decode, drawing straight
// into the BGRA buffer used by GPUI instead of resampling a full RGB decode.
bool opennf_decode_jpeg(const void *bytes, size_t length, unsigned width, unsigned height,
                        void *pixels, unsigned w, unsigned h) {
    @autoreleasepool {
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
        if (!data) return false;
        CGImageSourceRef source = CGImageSourceCreateWithData(data, NULL);
        CFRelease(data);
        if (!source) return false;
        CGImageRef image = copyJPEGPreview(source, width, height, 1, MAX(w,h), false);
        CFRelease(source);
        if (!image) return false;
        bool ok = drawBGRA(image, pixels, w, h);
        CGImageRelease(image);
        return ok;
    }
}

void opennf_jpeg_thumbnail(const void *bytes, size_t length, unsigned width, unsigned height,
                           unsigned orientation, unsigned edge, bool embedded, void *context, ReceiveImage receive) {
    @autoreleasepool {
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
        if (!data) return;
        NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCache: @NO};
        CGImageSourceRef source = CGImageSourceCreateWithData(data, (__bridge CFDictionaryRef)options);
        CFRelease(data);
        if (!source) return;
        CGImageRef image = copyJPEGPreview(source, width, height, orientation, edge, embedded);
        CFRelease(source);
        if (!image) return;
        sendImage(image, false, context, receive);
        CGImageRelease(image);
    }
}

void opennf_encode_rgb(const void *pixels, unsigned width, unsigned height,
                       void *context, ReceiveImage receive) {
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
            sendImage(image, false, context, receive);
            CGImageRelease(image);
        }
    }
}

size_t opennf_thumbnail(const char *path, bool pdf, unsigned edge, void *context, ReceiveImage receive) {
    @autoreleasepool {
        NSURL *url = fileURL(path, NO);
        if (!url) return 0;
        size_t pages = 0;
        CGImageRef image = pdf ? copyFirstPage(url, edge, &pages) : copyVideoFrame(url, edge);
        if (!image) return pages;
        sendImage(image, false, context, receive);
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
