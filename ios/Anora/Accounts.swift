import SwiftUI
import WebKit

/// A cookie as `Service::save` (crates/auth/src/window.rs) reads it.
struct LoginCookie: Encodable {
    var name: String
    var value: String
    var domain: String
    var path: String
}

enum Account: String, Identifiable {
    case youtube, spotify, lastfm, listenbrainz, navidrome
    var id: String { rawValue }

    var name: String {
        switch self {
        case .youtube: "YouTube Music"
        case .spotify: "Spotify"
        case .lastfm: "Last.fm"
        case .listenbrainz: "ListenBrainz"
        case .navidrome: "Navidrome"
        }
    }

    var icon: String {
        switch self {
        case .youtube: "play.circle"
        case .spotify: "waveform.circle"
        case .lastfm: "dot.radiowaves.left.and.right"
        case .listenbrainz: "headphones"
        case .navidrome: "server.rack"
        }
    }

    var about: String {
        switch self {
        case .youtube: "Your playlists and your own recommendations"
        case .spotify: "Your playlists, played from YouTube Music"
        case .lastfm, .listenbrainz: "Keeps a record of what you play"
        case .navidrome: "The music on your own server"
        }
    }

    /// Where the service signs people in, as on the desktop (`Service::sign_in_url`).
    var page: URL? {
        switch self {
        case .youtube: URL(string: "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F")
        case .spotify: URL(string: "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F")
        case .lastfm, .listenbrainz, .navidrome: nil
        }
    }

    /// Whether these are the cookies of someone signed in; `host` is the page's.
    func signedIn(_ cookies: [HTTPCookie], host: String?) -> Bool {
        func has(_ name: String, _ domain: String) -> Bool { cookies.contains { $0.name == name && $0.domain.hasSuffix(domain) } }
        switch self {
        case .youtube:
            // YouTube's own come last, after Google's.
            return has("SAPISID", "youtube.com") && (has("__Secure-1PSID", "youtube.com") || has("SID", "youtube.com"))
                && (has("LOGIN_INFO", "youtube.com") || host == "music.youtube.com")
        case .spotify: return has("sp_dc", "spotify.com")
        case .lastfm, .listenbrainz, .navidrome: return false
        }
    }
}

struct Login: Decodable {
    var name: String
    /// The service ended it, so it has to be done again.
    var expired: Bool
}

struct Logins: Decodable {
    var youtube: Login?
    var spotify: Login?
    var lastfm: Login?
    var listenbrainz: Login?
    var navidrome: Login?
    var lastfmKey: Bool

    subscript(_ account: Account) -> Login? {
        switch account {
        case .youtube: youtube
        case .spotify: spotify
        case .lastfm: lastfm
        case .listenbrainz: listenbrainz
        case .navidrome: navidrome
        }
    }
}

let anoraDiscord = URL(string: "https://discord.gg/P4dJtnqy7D")!

/// The newest version on GitHub, when it is later than this one. iPhone apps from outside the App Store can't update themselves.
struct NewVersion {
    var name: String
    var page: URL

    static let current = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0"

    static func find() async -> NewVersion? {
        struct Release: Decodable {
            struct File: Decodable { var name: String }
            var tag_name: String
            var assets: [File]
        }
        guard let (data, _) = try? await URLSession.shared.data(from: URL(string: "https://api.github.com/repos/skidium/Anora/releases/latest")!),
              let release = try? JSONDecoder().decode(Release.self, from: data), release.assets.contains(where: { $0.name.hasSuffix(".ipa") }) else { return nil }
        let name = String(release.tag_name.drop { $0 == "v" })
        guard name.compare(current, options: .numeric) == .orderedDescending,
              let page = URL(string: "https://github.com/skidium/Anora/releases/tag/\(release.tag_name)") else { return nil }
        return NewVersion(name: name, page: page)
    }
}

/// Offers Anora's Discord and to sign in at the first start, tells of a new version, and keeps private plays from Last.fm.
struct AccountsStart: ViewModifier {
    @Environment(Library.self) private var library
    @AppStorage("askedToSignIn") private var asked = false
    @AppStorage("askedDiscord") private var invited = false
    @AppStorage("toldVersion") private var told = ""
    @Environment(\.openURL) private var openURL
    @State private var asking = false
    @State private var inviting = false
    @State private var telling = false
    @State private var new: NewVersion?

    private func askToSignIn() {
        asking = !asked
        asked = true
    }

    func body(content: Content) -> some View {
        content
            .onAppear {
                inviting = !invited
                invited = true
                if !inviting { askToSignIn() }
            }
            .alert("Join Anora on Discord?", isPresented: $inviting) {
                Button("Join") { openURL(anoraDiscord); askToSignIn() }
                Button("Not Now", role: .cancel) { askToSignIn() }
            } message: {
                Text("It's the easiest place to report bugs, ask for features and hear about new versions. You can also join later from Settings.")
            }
            .task {
                // Over another question it would be lost; then the next start tells.
                guard let found = await NewVersion.find(), found.name != told, !inviting, !asking else { return }
                new = found
                told = found.name
                telling = true
            }
            .alert("Anora \(new?.name ?? "") Is Available", isPresented: $telling, presenting: new) { new in
                Button("See It") { openURL(new.page) }
                Button("Not Now", role: .cancel) {}
            } message: { _ in
                Text("You have \(NewVersion.current). If you added Anora's source to AltStore or SideStore, update it there. If not, download the new file from Anora's page and install it the way you installed this one.")
            }
            .sheet(isPresented: $asking) {
                NavigationStack {
                    SignInView().toolbar {
                        ToolbarItem(placement: .confirmationAction) { Button("Not Now") { asking = false } }
                    }
                }
            }
            .onChange(of: library.mobile.privateSession, initial: true) { _, on in
                Task { let _: Nothing? = try? await Core.call(Command(cmd: "private", on: on), on: Core.player) }
                DiscordStatus.shared.update()
            }
    }
}

struct SignInView: View {
    @Environment(Library.self) private var library
    @AppStorage("signIns") private var signIns = 0
    @State private var logins: Logins?
    @State private var page: Account?
    @State private var approval: URL?
    @State private var busy: Account?
    /// What went wrong, shown in the service's own row: the keyboard can hide the rest.
    @State private var problems: [Account: String] = [:]
    @State private var enteringKey = false
    @State private var enteringToken = false
    @State private var token = ""
    @State private var key = ""
    @State private var secret = ""
    @State private var user = ""
    @State private var password = ""

    var body: some View {
        @Bindable var store = library.mobile
        Form {
            Section {
                row(.youtube)
                if connected(.youtube) {
                    Toggle(isOn: $store.choices.favouritesOnYoutube) {
                        Text("Favourites on YouTube Music")
                        Text("The star also adds the song to Liked Music on YouTube Music.")
                    }
                }
                row(.spotify)
            } footer: {
                Text("You sign in on the service's own page, which closes by itself. Anora never sees your password.")
            }
            DiscordSection()
            Section {
                row(.lastfm)
                if enteringKey, !connected(.lastfm) {
                    if logins?.lastfmKey == true { passwordFields } else { keyFields }
                }
                if connected(.lastfm) { Toggle("Send Plays to Last.fm", isOn: $store.choices.lastfm) }
            } footer: {
                Text(logins?.lastfmKey == false ? "Last.fm needs a free API key of your own. You only enter it once." : "Your name and password go only to Last.fm. Anora keeps the sign-in it gives back, not your password.")
            }
            Section {
                row(.listenbrainz)
                if enteringToken {
                    if let link = URL(string: "https://listenbrainz.org/settings/") { Link("Open ListenBrainz Settings", destination: link) }
                    SecureField("User token", text: $token).accessibilityIdentifier("listenbrainz-token").submitLabel(.go).onSubmit(connectToken)
                    Button("Save and Connect", action: connectToken).disabled(token.isEmpty || busy != nil)
                }
                if connected(.listenbrainz) { Toggle("Send Plays to ListenBrainz", isOn: $store.choices.listenbrainz) }
            } footer: {
                if enteringToken { Text("Copy the user token from your ListenBrainz settings and paste it here.") }
            }
            if connected(.lastfm) || connected(.listenbrainz) {
                Section {
                    Toggle(isOn: $store.choices.nowPlaying) {
                        Text("Show What's Playing Now")
                        Text("On Last.fm and ListenBrainz.")
                    }
                }
            }
        }
        .navigationTitle("Sign In to Anora")
        .navigationBarTitleDisplayMode(.inline)
        .task { await refresh() }
        .sheet(item: $page) { account in
            WebSheet(title: account.name, url: account.page, account: account) { cookies in
                page = nil
                run(account) {
                    let kept = cookies.map { LoginCookie(name: $0.name, value: $0.value, domain: $0.domain, path: $0.path) }
                    let _: Nothing? = try await Core.call(Command(cmd: "sign_in", account: account.rawValue, cookies: kept))
                    if account == .youtube { signIns += 1 }
                }
            }
        }
        .sheet(isPresented: Binding { approval != nil } set: { if !$0 { approval = nil } }) {
            WebSheet(title: "Last.fm", url: approval)
                .task {
                    // Closes once Anora is allowed on the page.
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .seconds(3))
                        guard !Task.isCancelled else { return }
                        if (try? await Core.call(Command(cmd: "lastfm_finish"))) == true { break }
                    }
                    approval = nil
                    enteringKey = false
                    await refresh()
                }
        }
    }

    private func connected(_ account: Account) -> Bool { logins?[account].map { !$0.expired } ?? false }

    private func connectToken() {
        guard !token.isEmpty, busy == nil else { return }
        run(.listenbrainz) {
            let _: String = try await Core.page(Command(cmd: "listenbrainz_connect", token: token.trimmingCharacters(in: .whitespacesAndNewlines)))
            token = ""
            enteringToken = false
        }
    }

    private func row(_ account: Account) -> some View {
        let login = logins?[account]
        return HStack(spacing: 14) {
            Image(systemName: account.icon).font(.title2).foregroundStyle(.accent).frame(width: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(account.name).font(.headline)
                if let problem = problems[account] {
                    Text(problem).font(.footnote).foregroundStyle(.red)
                } else {
                    Text(line(login) ?? account.about).font(.footnote).foregroundStyle(.secondary)
                }
            }
            Spacer()
            if busy == account || logins == nil {
                ProgressView()
            } else if let login, !login.expired {
                Button("Sign Out") {
                    run(account) {
                        let _: Nothing? = try await Core.call(Command(cmd: "sign_out", account: account.rawValue))
                        if account == .youtube { signIns += 1 }
                    }
                }
                .accessibilityLabel("Sign out of \(account.name)")
            } else {
                Button(account.page == nil ? "Connect" : "Sign In") { start(account) }
                    .buttonStyle(.borderedProminent)
                    .accessibilityLabel("Sign in to \(account.name)")
                    .accessibilityIdentifier("sign-in-\(account.rawValue)")
            }
        }
        .padding(.vertical, 6)
    }

    private func line(_ login: Login?) -> String? {
        guard let login else { return nil }
        if login.expired { return "The sign-in has ended. Sign in again." }
        return login.name.isEmpty ? "Signed in" : "Signed in as \(login.name)"
    }

    @ViewBuilder private var keyFields: some View {
        if let link = URL(string: "https://www.last.fm/api/account/create") {
            Link("Get a free API key", destination: link)
        }
        TextField("API key", text: $key).accessibilityIdentifier("lastfm-key")
            .textInputAutocapitalization(.never).autocorrectionDisabled()
        TextField("Shared secret", text: $secret).accessibilityIdentifier("lastfm-secret")
            .textInputAutocapitalization(.never).autocorrectionDisabled()
            .submitLabel(.go)
            .onSubmit { if !key.isEmpty, !secret.isEmpty, busy == nil { connect(key: key, secret: secret) } }
        Button("Save and Connect") { connect(key: key, secret: secret) }
            .disabled(key.isEmpty || secret.isEmpty || busy != nil)
            .accessibilityIdentifier("lastfm-connect")
    }

    @ViewBuilder private var passwordFields: some View {
        TextField("Last.fm username", text: $user).accessibilityIdentifier("lastfm-user")
            .textContentType(.username).textInputAutocapitalization(.never).autocorrectionDisabled()
        SecureField("Password", text: $password).accessibilityIdentifier("lastfm-password")
            .textContentType(.password)
            .submitLabel(.go)
            .onSubmit(signInToLastfm)
        Button("Sign In", action: signInToLastfm)
            .disabled(user.isEmpty || password.isEmpty || busy != nil)
            .accessibilityIdentifier("lastfm-sign-in")
        // Last.fm may turn names and passwords away for a key without its Pro plan; its own page always works.
        Button("Use Last.fm's Page Instead") { connect() }
            .disabled(busy != nil)
    }

    private func signInToLastfm() {
        guard !user.isEmpty, !password.isEmpty, busy == nil else { return }
        run(.lastfm) {
            defer { password = "" }
            let _: Bool = try await Core.page(Command(cmd: "lastfm_sign_in", user: user, password: password))
            enteringKey = false
        }
    }

    private func start(_ account: Account) {
        problems[account] = nil
        if account.page != nil {
            page = account
        } else if account == .listenbrainz {
            enteringToken = true
        } else {
            enteringKey = true
        }
    }

    private func connect(key: String? = nil, secret: String? = nil) {
        run(.lastfm) {
            let url: String = try await Core.page(Command(cmd: "lastfm_start", key: key, secret: secret))
            approval = URL(string: url)
        }
    }

    private func run(_ account: Account, _ work: @escaping () async throws -> Void) {
        problems[account] = nil
        busy = account
        Task {
            do { try await work() } catch { problems[account] = error.localizedDescription }
            await refresh()
            busy = nil
        }
    }

    private func refresh() async {
        do { logins = try await Core.page(Command(cmd: "accounts")) as Logins } catch { problems[.youtube] = error.localizedDescription }
    }
}

/// A service's own page, with a sign-in kept apart from every other: nothing
/// of it stays once the sheet is gone.
private struct WebSheet: View {
    var title: String
    var url: URL?
    var account: Account?
    var signedIn: ([HTTPCookie]) -> Void = { _ in }
    @Environment(\.dismiss) private var dismiss
    @State private var host = ""

    var body: some View {
        NavigationStack {
            Group {
                if let url { WebPage(url: url, account: account, host: $host, signedIn: signedIn) }
            }
            .navigationTitle(title)
            // Whose page it is, as a browser's address bar would say.
            .navigationSubtitle(host)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
        }
        .interactiveDismissDisabled()
    }
}

private struct WebPage: UIViewRepresentable {
    var url: URL
    var account: Account?
    @Binding var host: String
    var signedIn: ([HTTPCookie]) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.allowsBackForwardNavigationGestures = true
        context.coordinator.view = view
        configuration.websiteDataStore.httpCookieStore.add(context.coordinator)
        view.load(URLRequest(url: url))
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}

    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        view.configuration.websiteDataStore.httpCookieStore.remove(coordinator)
    }

    @MainActor final class Coordinator: NSObject, WKHTTPCookieStoreObserver, WKNavigationDelegate, WKUIDelegate {
        private let page: WebPage
        private var done = false
        weak var view: WKWebView?

        init(_ page: WebPage) { self.page = page }

        func cookiesDidChange(in store: WKHTTPCookieStore) { look(in: store) }

        func webView(_ view: WKWebView, didCommit navigation: WKNavigation!) { page.host = view.url?.host() ?? "" }

        func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) { look(in: view.configuration.websiteDataStore.httpCookieStore) }

        /// "Continue with ..." asks for a window of its own; it opens in this one.
        func webView(_ view: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction,
                     windowFeatures: WKWindowFeatures) -> WKWebView? {
            view.load(action.request)
            return nil
        }

        private func look(in store: WKHTTPCookieStore) {
            guard let account = page.account, !done else { return }
            Task {
                let cookies = await store.allCookies()
                guard !done, account.signedIn(cookies, host: view?.url?.host()) else { return }
                done = true
                page.signedIn(cookies)
            }
        }
    }
}

/// The listener's own playlists at a service.
struct AccountPlaylistsView: View {
    var account: Account
    @State private var signingIn = false
    @State private var visit = 0

    var body: some View {
        Loading { try await Core.call(Command(cmd: "account_playlists", account: account.rawValue)) as [MusicItem]? } content: { items in
            if let items {
                ScrollView { ItemGridContent(items: items).padding(.vertical, 12) }
            } else {
                ContentUnavailableView {
                    Label("Not Signed In", systemImage: account.icon)
                } description: {
                    Text("Sign in to see your \(account.name) playlists.")
                } actions: {
                    Button("Sign In") { signingIn = true }.buttonStyle(.glass)
                }
            }
        }
        .id(visit)
        .navigationTitle(account.name)
        .sheet(isPresented: $signingIn, onDismiss: { visit += 1 }) {
            NavigationStack {
                SignInView().toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { signingIn = false } }
                }
            }
        }
    }
}

extension Track {
    /// The song's own page, to share.
    var link: URL? {
        if ["local:", "navidrome:", "shared:"].contains(where: videoId.hasPrefix) { return nil }
        if videoId.hasPrefix("spotify:") { return URL(string: "https://open.spotify.com/track/\(videoId.dropFirst(8))") }
        return URL(string: "https://music.youtube.com/watch?v=\(videoId)")
    }
}
