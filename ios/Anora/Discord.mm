#import "Discord.h"

#if __has_include(<discord_partner_sdk/discordpp.h>)
#define DISCORDPP_IMPLEMENTATION
#import <discord_partner_sdk/discordpp.h>

#include <memory>
#include <optional>
#include <string>

using discordpp::Client;

// Anora's own application on Discord; public, not a secret.
static const uint64_t app = 1587182678476726466;
static std::shared_ptr<Client> client;
static std::optional<discordpp::Activity> shown;
static void (^expired)(void);
/// Off once signed out, for answers still on their way.
static BOOL wanted = NO;

static NSString *words(const discordpp::ClientResult &result) { return @(result.Error().c_str()); }

static void send() {
    if (!client || client->GetStatus() != Client::Status::Ready) return;
    if (!shown) return client->ClearRichPresence();
    client->UpdateRichPresence(*shown, [](discordpp::ClientResult result) {
        if (!result.Successful()) NSLog(@"Discord status: %@", words(result));
    });
}

static void ready() {
    if (client) return;
    client = std::make_shared<Client>();
    client->SetApplicationId(app);
    // The music's sound is Anora's; the kit must not touch it.
    client->SetEngineManagedAudioSession(true);
    client->SetStatusChangedCallback([](Client::Status status, Client::Error, int32_t) {
        if (status == Client::Status::Ready) send();
    });
    client->SetTokenExpirationCallback([] { if (expired) expired(); });
}

static Client::TokenExchangeCallback signedIn(DiscordSignIn done) {
    return [done](discordpp::ClientResult result, std::string access, std::string refresh, discordpp::AuthorizationTokenType type, int32_t, std::string) {
        if (!result.Successful()) {
            int status = static_cast<int>(result.Status());
            return done(nil, words(result), status == 400 || status == 401);
        }
        if (!wanted) return;
        done(@(refresh.c_str()), nil, NO);
        client->UpdateToken(type, access, [](discordpp::ClientResult result) {
            if (result.Successful() && wanted && client->GetStatus() == Client::Status::Disconnected) client->Connect();
        });
    };
}

void discord_link(DiscordSignIn done) {
    ready();
    wanted = YES;
    auto verifier = client->CreateAuthorizationCodeVerifier();
    discordpp::AuthorizationArgs args;
    args.SetClientId(app);
    args.SetScopes(Client::GetDefaultPresenceScopes());
    args.SetCodeChallenge(verifier.Challenge());
    client->Authorize(args, [done, secret = verifier.Verifier()](discordpp::ClientResult result, std::string code, std::string redirect) {
        if (!result.Successful()) return done(nil, words(result), NO);
        if (wanted) client->GetToken(app, code, secret, redirect, signedIn(done));
    });
}

void discord_resume(NSString *refresh, DiscordSignIn done) {
    ready();
    wanted = YES;
    client->RefreshToken(app, refresh.UTF8String, signedIn(done));
}

void discord_unlink(NSString *refresh) {
    ready();
    wanted = NO;
    shown.reset();
    client->RevokeToken(app, refresh.UTF8String, [](discordpp::ClientResult) {});
    client->Disconnect();
}

void discord_on_expiry(void (^then)(void)) { expired = then; }

void discord_show(NSString *title, NSString *artist, NSString *album, NSString *cover, NSString *link, uint64_t start, uint64_t end) {
    discordpp::Activity activity;
    activity.SetType(discordpp::ActivityTypes::Listening);
    activity.SetStatusDisplayType(discordpp::StatusDisplayTypes::State);
    activity.SetDetails(title.UTF8String);
    activity.SetState(artist.UTF8String);
    discordpp::ActivityAssets assets;
    assets.SetLargeImage(cover.UTF8String);
    if (album) assets.SetLargeText(album.UTF8String);
    activity.SetAssets(assets);
    discordpp::ActivityTimestamps times;
    times.SetStart(start);
    if (end) times.SetEnd(end);
    activity.SetTimestamps(times);
    if (link) {
        activity.SetDetailsUrl(link.UTF8String);
        discordpp::ActivityButton listen;
        listen.SetLabel("Listen");
        listen.SetUrl(link.UTF8String);
        activity.AddButton(listen);
    }
    discordpp::ActivityButton get;
    get.SetLabel("Get Anora");
    get.SetUrl("https://github.com/skidium/Anora");
    activity.AddButton(get);
    shown = activity;
    send();
}

void discord_clear(void) {
    shown.reset();
    send();
}

void discord_pump(void) { discordpp::RunCallbacks(); }

BOOL discord_offline(void) { return !client || client->GetStatus() == Client::Status::Disconnected; }

#else
// Built without Discord's kit, see .github/discord-kit.sh.
void discord_link(DiscordSignIn done) { done(nil, @"This build of Anora was made without Discord", NO); }
void discord_resume(NSString *, DiscordSignIn done) { done(nil, @"This build of Anora was made without Discord", NO); }
void discord_unlink(NSString *) {}
void discord_on_expiry(void (^)(void)) {}
void discord_show(NSString *, NSString *, NSString *, NSString *, NSString *, uint64_t, uint64_t) {}
void discord_clear(void) {}
void discord_pump(void) {}
BOOL discord_offline(void) { return YES; }
#endif
