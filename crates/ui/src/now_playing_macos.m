// macOS Now Playing: what Control Center, the media keys and notch apps show
// and control. Everything up to the seek bar uses MPNowPlayingInfoCenter's
// public interface. The upcoming songs go through its playback queue data
// source, which Apple keeps private: each such call is checked for first, so
// a macOS without it only loses the queue.

#import <AppKit/AppKit.h>
#import <MediaPlayer/MediaPlayer.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/message.h>

// Same numbers as `mac::command` in media_controls.rs.
enum { kPlayPause, kPlay, kPause, kNext, kPrevious, kSeek, kPlayItem };

typedef void (*AnoraCommand)(int command, double value, const char *item);

@interface AnoraNowPlaying : NSObject
@property(nonatomic) AnoraCommand command;
/// The playing song, then the upcoming ones, as the dictionaries Rust sent.
@property(atomic, copy) NSArray<NSDictionary *> *songs;
@property(nonatomic, copy) NSDictionary *info;
/// When `info` was told; its position counts from then.
@property(nonatomic) CFTimeInterval told;
/// The playing song as the queue has it: kept, as macOS follows its changes.
@property(atomic, strong) id item;
@property(atomic, copy) NSString *itemID;
@property(nonatomic, strong) NSCache<NSString *, NSImage *> *covers;
@property(nonatomic, strong) NSURLSession *session;
@end

// From libSystem's Block_private.h.
extern const char *_Block_signature(void *block);

static void fill_item(id item, NSDictionary *song) {
    void (^text)(NSString *, NSString *) = ^(NSString *setter, NSString *value) {
        SEL sel = NSSelectorFromString(setter);
        if (value.length && [item respondsToSelector:sel]) ((void (*)(id, SEL, id))objc_msgSend)(item, sel, value);
    };
    text(@"setTitle:", song[@"title"]);
    text(@"setTrackArtistName:", song[@"artist"]);
    text(@"setAlbumName:", song[@"album"]);
    SEL duration = NSSelectorFromString(@"setDuration:");
    if ([item respondsToSelector:duration]) ((void (*)(id, SEL, double))objc_msgSend)(item, duration, [song[@"duration"] doubleValue]);
    SEL art = NSSelectorFromString(@"setHasArtwork:");
    if ([song[@"cover"] length] && [item respondsToSelector:art]) ((void (*)(id, SEL, BOOL))objc_msgSend)(item, art, YES);
}

static id make_item(NSDictionary *song) {
    Class cls = NSClassFromString(@"MPNowPlayingContentItem");
    SEL init = NSSelectorFromString(@"initWithIdentifier:");
    if (![cls instancesRespondToSelector:init]) return nil;
    id item = ((id(*)(id, SEL, id))objc_msgSend)([cls alloc], init, song[@"id"]);
    fill_item(item, song);
    return item;
}

static void place_item(id item, double position, float rate) {
    SEL sel = NSSelectorFromString(@"setElapsedTime:playbackRate:");
    if ([item respondsToSelector:sel]) ((void (*)(id, SEL, double, float))objc_msgSend)(item, sel, position, rate);
}

static BOOL can_queue(MPNowPlayingInfoCenter *center) {
    return [center respondsToSelector:NSSelectorFromString(@"setPlaybackQueueDataSource:")]
        && [center respondsToSelector:NSSelectorFromString(@"invalidatePlaybackQueue")]
        && [NSClassFromString(@"MPNowPlayingContentItem") instancesRespondToSelector:NSSelectorFromString(@"initWithIdentifier:")];
}

static id queue_command(void) {
    SEL sel = NSSelectorFromString(@"playItemInQueueCommand");
    MPRemoteCommandCenter *center = MPRemoteCommandCenter.sharedCommandCenter;
    return [center respondsToSelector:sel] ? ((id(*)(id, SEL))objc_msgSend)(center, sel) : nil;
}

/// A cover is a web address or a file: a plain path, or `file://` and the
/// path as it is, not escaped (as `art.rs` reads it).
static NSURL *cover_url(NSString *address) {
    if ([address hasPrefix:@"file://"]) address = [address substringFromIndex:7];
    return [address hasPrefix:@"/"] ? [NSURL fileURLWithPath:address] : [NSURL URLWithString:address];
}

@implementation AnoraNowPlaying

- (instancetype)init {
    if ((self = [super init])) {
        _songs = @[];
        _covers = [NSCache new];
        _covers.countLimit = 60;
        NSURLSessionConfiguration *config = NSURLSessionConfiguration.defaultSessionConfiguration;
        config.timeoutIntervalForRequest = 15;
        _session = [NSURLSession sessionWithConfiguration:config];
    }
    return self;
}

- (void)listen {
    MPRemoteCommandCenter *center = MPRemoteCommandCenter.sharedCommandCenter;
    AnoraCommand send = self.command;
    void (^on)(MPRemoteCommand *, int) = ^(MPRemoteCommand *command, int number) {
        command.enabled = YES;
        [command addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent *event) {
            send(number, 0, NULL);
            return MPRemoteCommandHandlerStatusSuccess;
        }];
    };
    on(center.togglePlayPauseCommand, kPlayPause);
    on(center.playCommand, kPlay);
    on(center.pauseCommand, kPause);
    on(center.nextTrackCommand, kNext);
    on(center.previousTrackCommand, kPrevious);
    center.changePlaybackPositionCommand.enabled = YES;
    [center.changePlaybackPositionCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent *event) {
        if (![event isKindOfClass:MPChangePlaybackPositionCommandEvent.class]) return MPRemoteCommandHandlerStatusCommandFailed;
        send(kSeek, ((MPChangePlaybackPositionCommandEvent *)event).positionTime, NULL);
        return MPRemoteCommandHandlerStatusSuccess;
    }];
    MPNowPlayingInfoCenter *info = MPNowPlayingInfoCenter.defaultCenter;
    if (!can_queue(info)) return;
    ((void (*)(id, SEL, id))objc_msgSend)(info, NSSelectorFromString(@"setPlaybackQueueDataSource:"), self);
    __weak AnoraNowPlaying *weak = self;
    MPRemoteCommand *play = queue_command();
    play.enabled = YES;
    [play addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent *event) {
        SEL sel = NSSelectorFromString(@"contentItemID");
        NSString *item = [event respondsToSelector:sel] ? ((id(*)(id, SEL))objc_msgSend)(event, sel) : nil;
        if (![item isKindOfClass:NSString.class] || ![weak song:item]) return MPRemoteCommandHandlerStatusNoSuchContent;
        send(kPlayItem, 0, item.UTF8String);
        return MPRemoteCommandHandlerStatusSuccess;
    }];
}

- (NSDictionary *)song:(NSString *)identifier {
    for (NSDictionary *song in self.songs) {
        if ([song[@"id"] isEqual:identifier]) return song;
    }
    return nil;
}

- (void)cover:(NSString *)address then:(void (^)(NSImage *))done {
    if (!address.length) return done(nil);
    NSImage *known = [self.covers objectForKey:address];
    if (known) return done(known);
    NSURL *url = cover_url(address);
    if (!url) return done(nil);
    [[self.session dataTaskWithURL:url completionHandler:^(NSData *data, NSURLResponse *response, NSError *error) {
        NSImage *image = data.length ? [[NSImage alloc] initWithData:data] : nil;
        if (image) [self.covers setObject:image forKey:address];
        done(image);
    }] resume];
}

// ---- the queue data source (macOS calls these on its own queue) ----

- (NSString *)nowPlayingInfoCenter:(id)center contentItemIDForOffset:(NSInteger)offset {
    NSArray<NSDictionary *> *songs = self.songs;
    return offset >= 0 && offset < (NSInteger)songs.count ? songs[offset][@"id"] : nil;
}

- (id)nowPlayingInfoCenter:(id)center contentItemForID:(NSString *)identifier {
    if ([identifier isEqual:self.itemID] && self.item) return self.item;
    NSDictionary *song = [self song:identifier];
    return song ? make_item(song) : nil;
}

- (void)nowPlayingInfoCenter:(id)center artworkForContentItem:(id)item size:(CGSize)size completion:(void (^)(NSImage *, NSError *))done {
    // Private, so nothing promises its shape: a callback that isn't
    // (image, error) any more is left alone.
    const char *shape = _Block_signature((__bridge void *)done);
    if (!shape || strcmp(shape, "v24@?0@\"NSImage\"8@\"NSError\"16") != 0) return;
    NSString *identifier = ((id(*)(id, SEL))objc_msgSend)(item, NSSelectorFromString(@"identifier"));
    [self cover:[self song:identifier][@"cover"] then:^(NSImage *image) {
        dispatch_async(dispatch_get_main_queue(), ^{
            done(image, image ? nil : [NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorResourceUnavailable userInfo:nil]);
        });
    }];
}

// ---- what Rust tells (main thread) ----

- (void)show:(NSDictionary *)state {
    MPNowPlayingInfoCenter *center = MPNowPlayingInfoCenter.defaultCenter;
    NSArray<NSDictionary *> *songs = state[@"songs"] ?: @[];
    NSDictionary *song = songs.firstObject;
    BOOL moved = ![songs isEqual:self.songs];
    self.songs = songs;
    if (!song) {
        self.info = nil;
        self.item = self.itemID = nil;
        center.nowPlayingInfo = nil;
        center.playbackState = MPNowPlayingPlaybackStateStopped;
    } else {
        NSMutableDictionary *info = [NSMutableDictionary dictionary];
        info[MPMediaItemPropertyTitle] = song[@"title"];
        info[MPMediaItemPropertyArtist] = song[@"artist"];
        if ([song[@"album"] length]) info[MPMediaItemPropertyAlbumTitle] = song[@"album"];
        if ([song[@"duration"] doubleValue] > 0) info[MPMediaItemPropertyPlaybackDuration] = song[@"duration"];
        info[MPNowPlayingInfoPropertyMediaType] = @(MPNowPlayingInfoMediaTypeAudio);
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = state[@"position"];
        BOOL playing = [state[@"playing"] boolValue];
        info[MPNowPlayingInfoPropertyPlaybackRate] = playing ? state[@"rate"] : @0;
        info[MPNowPlayingInfoPropertyDefaultPlaybackRate] = state[@"rate"];
        NSString *cover = song[@"cover"];
        NSImage *image = cover.length ? [self.covers objectForKey:cover] : nil;
        if (image) info[MPMediaItemPropertyArtwork] = [self artwork:image];
        if (can_queue(center)) {
            if (![song[@"id"] isEqual:self.itemID]) {
                self.item = make_item(song);
                self.itemID = song[@"id"];
            } else if (moved) {
                fill_item(self.item, song);
            }
            place_item(self.item, [state[@"position"] doubleValue], playing ? [state[@"rate"] floatValue] : 0);
        }
        self.info = info;
        self.told = CACurrentMediaTime();
        center.nowPlayingInfo = info;
        center.playbackState = playing ? MPNowPlayingPlaybackStatePlaying : MPNowPlayingPlaybackStatePaused;
        if (cover.length && !image) [self fetch:cover song:song[@"id"]];
    }
    if (moved && can_queue(center)) ((void (*)(id, SEL))objc_msgSend)(center, NSSelectorFromString(@"invalidatePlaybackQueue"));
}

- (MPMediaItemArtwork *)artwork:(NSImage *)image {
    return [[MPMediaItemArtwork alloc] initWithBoundsSize:image.size requestHandler:^NSImage *(CGSize size) { return image; }];
}

/// Adds the cover once it's here, if its song is still the one playing.
- (void)fetch:(NSString *)cover song:(NSString *)identifier {
    [self cover:cover then:^(NSImage *image) {
        if (!image) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            NSDictionary *now = self.songs.firstObject;
            if (![now[@"id"] isEqual:identifier] || ![now[@"cover"] isEqual:cover] || !self.info) return;
            if (self.info[MPMediaItemPropertyArtwork]) return;
            NSMutableDictionary *info = [self.info mutableCopy];
            info[MPMediaItemPropertyArtwork] = [self artwork:image];
            // The position is from before the download: bring it up to now.
            CFTimeInterval now_s = CACurrentMediaTime();
            double rate = [info[MPNowPlayingInfoPropertyPlaybackRate] doubleValue];
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @([info[MPNowPlayingInfoPropertyElapsedPlaybackTime] doubleValue] + (now_s - self.told) * rate);
            self.told = now_s;
            self.info = info;
            MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo = info;
        });
    }];
}

@end

static AnoraNowPlaying *shared;

void anora_now_playing_install(AnoraCommand command) {
    if (shared) return;
    shared = [AnoraNowPlaying new];
    shared.command = command;
    [shared listen];
}

/// `json`: {songs: [{id, title, artist, album, cover, duration}], playing, position, rate}.
void anora_now_playing_update(const uint8_t *json, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:json length:length];
        NSDictionary *state = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
        if ([state isKindOfClass:NSDictionary.class]) [shared show:state];
    }
}
