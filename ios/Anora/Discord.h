#import <Foundation/Foundation.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Discord's own kit (the Social SDK), which is C++. Everything here belongs on the main thread.
/// `refresh` is what the next start signs in with; Discord gives a new one each time.
typedef void (^DiscordSignIn)(NSString *_Nullable refresh, NSString *_Nullable error, BOOL refused);

/// Opens Discord, or its web page, to ask the person.
void discord_link(DiscordSignIn _Nonnull done);
void discord_resume(NSString *_Nonnull refresh, DiscordSignIn _Nonnull done);
void discord_unlink(NSString *_Nonnull refresh);
/// Called once, when the sign-in is about to run out.
void discord_on_expiry(void (^_Nonnull expired)(void));
/// `start` and `end` are milliseconds since 1970; an `end` of 0 shows no bar.
void discord_show(NSString *_Nonnull title, NSString *_Nonnull artist, NSString *_Nullable album, NSString *_Nonnull cover,
                  NSString *_Nullable link, uint64_t start, uint64_t end);
void discord_clear(void);
/// Lets the kit do its work; call it a few times a second.
void discord_pump(void);
/// Not connected, and not on the way there.
BOOL discord_offline(void);

#ifdef __cplusplus
}
#endif
