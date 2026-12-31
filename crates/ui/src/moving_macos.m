// Native macOS moving-cover (silent MP4/H.264) decoder using AVAssetReader.
// Outputs tightly-packed 32-bit BGRA frames (matching gpui RenderImage).

#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct AnoraVideo {
    CFTypeRef asset;
    CFTypeRef reader;
    CFTypeRef output;
    int width;
    int height;
} AnoraVideo;

static int setup_reader(AnoraVideo *v) {
    if (v->reader) {
        [(AVAssetReader *)(__bridge id)v->reader cancelReading];
        CFRelease(v->reader);
        v->reader = NULL;
    }
    if (v->output) {
        CFRelease(v->output);
        v->output = NULL;
    }
    AVURLAsset *asset = (__bridge AVURLAsset *)v->asset;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeVideo];
#pragma clang diagnostic pop
    if (tracks.count == 0) {
        return 0;
    }
    AVAssetTrack *track = tracks.firstObject;
    NSError *err = nil;
    AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:&err];
    if (!reader || err) {
        return 0;
    }
    NSDictionary *settings = @{
        (id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_32BGRA)
    };
    AVAssetReaderTrackOutput *output =
        [[AVAssetReaderTrackOutput alloc] initWithTrack:track outputSettings:settings];
    output.alwaysCopiesSampleData = NO;
    if (![reader canAddOutput:output]) {
        return 0;
    }
    [reader addOutput:output];
    if (![reader startReading]) {
        return 0;
    }
    v->reader = CFBridgingRetain(reader);
    v->output = CFBridgingRetain(output);
    return 1;
}

AnoraVideo *anora_video_open(const char *utf8_path) {
    @autoreleasepool {
        if (!utf8_path) {
            return NULL;
        }
        NSString *path = [NSString stringWithUTF8String:utf8_path];
        if (!path) {
            return NULL;
        }
        NSURL *url = [NSURL fileURLWithPath:path];
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        if (!asset) {
            return NULL;
        }
        AnoraVideo *v = (AnoraVideo *)calloc(1, sizeof(AnoraVideo));
        if (!v) {
            return NULL;
        }
        v->asset = CFBridgingRetain(asset);
        if (!setup_reader(v)) {
            if (v->asset) CFRelease(v->asset);
            free(v);
            return NULL;
        }
        return v;
    }
}

// Returns:
//   1 = decoded a frame into `out_buf` (malloc'd BGRA bytes of `w * h * 4`)
//   0 = end of stream (call anora_video_rewind to loop)
//  -1 = error
int anora_video_next_frame(
    AnoraVideo *v,
    uint8_t **out_buf,
    int *out_w,
    int *out_h,
    double *out_pts_sec
) {
    @autoreleasepool {
        if (!v || !v->output) {
            return -1;
        }
        AVAssetReaderTrackOutput *output = (__bridge AVAssetReaderTrackOutput *)v->output;
        CMSampleBufferRef sample = [output copyNextSampleBuffer];
        if (!sample) {
            AVAssetReader *reader = (__bridge AVAssetReader *)v->reader;
            if (reader && reader.status == AVAssetReaderStatusFailed) {
                return -1;
            }
            return 0;
        }
        CVImageBufferRef img = CMSampleBufferGetImageBuffer(sample);
        if (!img) {
            CFRelease(sample);
            return -1;
        }
        CMTime pts = CMSampleBufferGetPresentationTimeStamp(sample);
        double pts_sec = CMTIME_IS_VALID(pts) ? CMTimeGetSeconds(pts) : 0.0;
        if (pts_sec < 0.0) pts_sec = 0.0;

        CVPixelBufferLockBaseAddress(img, kCVPixelBufferLock_ReadOnly);
        size_t w = CVPixelBufferGetWidth(img);
        size_t h = CVPixelBufferGetHeight(img);
        size_t bpr = CVPixelBufferGetBytesPerRow(img);
        uint8_t *base = (uint8_t *)CVPixelBufferGetBaseAddress(img);
        if (!base || w == 0 || h == 0) {
            CVPixelBufferUnlockBaseAddress(img, kCVPixelBufferLock_ReadOnly);
            CFRelease(sample);
            return -1;
        }
        size_t row_bytes = w * 4;
        uint8_t *dst = (uint8_t *)malloc(row_bytes * h);
        if (!dst) {
            CVPixelBufferUnlockBaseAddress(img, kCVPixelBufferLock_ReadOnly);
            CFRelease(sample);
            return -1;
        }
        if (bpr == row_bytes) {
            memcpy(dst, base, row_bytes * h);
        } else {
            for (size_t y = 0; y < h; y++) {
                memcpy(dst + y * row_bytes, base + y * bpr, row_bytes);
            }
        }
        CVPixelBufferUnlockBaseAddress(img, kCVPixelBufferLock_ReadOnly);
        CFRelease(sample);

        *out_buf = dst;
        *out_w = (int)w;
        *out_h = (int)h;
        *out_pts_sec = pts_sec;
        v->width = (int)w;
        v->height = (int)h;
        return 1;
    }
}

void anora_video_free_buf(uint8_t *buf) {
    free(buf);
}

int anora_video_rewind(AnoraVideo *v) {
    @autoreleasepool {
        if (!v || !v->asset) {
            return 0;
        }
        return setup_reader(v);
    }
}

void anora_video_close(AnoraVideo *v) {
    @autoreleasepool {
        if (!v) return;
        if (v->reader) {
            [(AVAssetReader *)(__bridge id)v->reader cancelReading];
            CFRelease(v->reader);
        }
        if (v->output) CFRelease(v->output);
        if (v->asset) CFRelease(v->asset);
        free(v);
    }
}
