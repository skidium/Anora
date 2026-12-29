import SwiftUI

/// Shows what's playing on the person's Discord profile, through Discord's own kit.
@MainActor @Observable
final class DiscordStatus {
    static let shared = DiscordStatus()

    private(set) var linked = Keychain.discord != nil
    private(set) var busy = false
    private(set) var problem: String?
    /// The card Discord has now, so the same one isn't sent twice.
    @ObservationIgnored private var card: [String] = []
    @ObservationIgnored private var start = 0.0
    @ObservationIgnored private var pump: Timer?
    @ObservationIgnored private var tried = Date.distantPast

    func link() {
        guard !busy else { return }
        busy = true
        problem = nil
        run()
        discord_link { [self] refresh, error, _ in
            busy = false
            guard let refresh else { problem = error ?? "Discord didn't answer. Try again."; return }
            keep(refresh)
        }
    }

    func unlink() {
        if let refresh = Keychain.discord { discord_unlink(refresh) }
        Keychain.discord = nil
        linked = false
        busy = false
        card = []
    }

    func update() {
        guard linked else { return }
        let player = Shared.player, state = player.state
        guard let track = player.track, state.status == "playing", state.device == nil, !Shared.library.mobile.privateSession else {
            if !card.isEmpty { discord_clear() }
            card = []
            return
        }
        connect()
        let speed = state.speed ?? 1
        let began = Date.now.timeIntervalSince1970 - player.position() / speed
        // Covers from a file or someone's own server are nobody else's to fetch.
        let cover = track.link == nil ? nil : track.thumbnail.flatMap { $0.hasPrefix("https") && $0.count <= 256 ? $0 : nil }
        let new = [track.videoId, track.title, track.artistLine, track.album?.name ?? "", cover ?? "", "\(state.duration ?? 0)", "\(speed)"]
        guard new != card || abs(began - start) > 2 else { return }
        card = new
        start = began
        discord_show(Self.line(track.title), Self.line(track.artistLine), track.album.map { Self.line($0.name) },
                     cover ?? "https://skidium.github.io/Anora/assets/logo.png", track.link?.absoluteString,
                     UInt64(began * 1000), state.duration.map { UInt64((began + $0 / speed) * 1000) } ?? 0)
    }

    /// Signs in again with what the last time left, also after the connection was lost.
    private func connect(again: Bool = false) {
        guard let refresh = Keychain.discord, again || discord_offline(), Date.now.timeIntervalSince(tried) > 30 else { return }
        tried = .now
        run()
        discord_resume(refresh) { [self] new, error, refused in
            if let new { keep(new); return }
            NSLog("Discord: %@", error ?? "")
            guard refused else { return }
            Keychain.discord = nil
            linked = false
            problem = "Discord signed you out. Connect again."
        }
    }

    private func keep(_ refresh: String) {
        Keychain.discord = refresh
        linked = true
        card = []
        update()
    }

    private func run() {
        guard pump == nil else { return }
        discord_on_expiry { [self] in connect(again: true) }
        let timer = Timer(timeInterval: 0.25, repeats: true) { _ in discord_pump() }
        RunLoop.main.add(timer, forMode: .common)
        pump = timer
    }

    /// Discord turns a card away over a line outside 2 to 128 characters.
    private static func line(_ text: String) -> String {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.unicodeScalars.count > 128 { return String(String.UnicodeScalarView(text.unicodeScalars.prefix(127))) + "…" }
        return text.unicodeScalars.count < 2 ? text + "\u{200B}\u{200B}" : text
    }
}

/// The phone's own safe place for sign-ins.
private enum Keychain {
    private static let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: "app.anora.ios.discord", kSecAttrAccount: "refresh"]

    static var discord: String? {
        get {
            var found: CFTypeRef?
            guard SecItemCopyMatching(query.merging([kSecReturnData: true]) { $1 } as CFDictionary, &found) == errSecSuccess else { return nil }
            return (found as? Data).flatMap { String(data: $0, encoding: .utf8) }
        }
        set {
            SecItemDelete(query as CFDictionary)
            guard let newValue else { return }
            let new: [CFString: Any] = [kSecValueData: Data(newValue.utf8), kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlock]
            let status = SecItemAdd(query.merging(new) { $1 } as CFDictionary, nil)
            if status != errSecSuccess { NSLog("Discord sign-in not kept: %d", status) }
        }
    }
}

struct DiscordSection: View {
    private var discord: DiscordStatus { .shared }

    var body: some View {
        Section {
            HStack(spacing: 14) {
                Image(systemName: "gamecontroller").font(.title2).foregroundStyle(.accent).frame(width: 30)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Discord").font(.headline)
                    if let problem = discord.problem {
                        Text(problem).font(.footnote).foregroundStyle(.red)
                    } else {
                        Text(discord.linked ? "Connected" : "Shows what you play on your profile").font(.footnote).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if discord.busy {
                    ProgressView()
                } else if discord.linked {
                    Button("Sign Out") { discord.unlink() }.accessibilityLabel("Sign out of Discord")
                } else {
                    Button("Connect") { discord.link() }.buttonStyle(.borderedProminent).accessibilityLabel("Connect Discord")
                }
            }
        } footer: {
            Text("You allow it in the Discord app or on its page. Anora never sees your password.")
        }
    }
}
