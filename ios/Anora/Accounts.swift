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
    case youtube, spotify, lastfm
    var id: String { rawValue }

    var name: String {
        switch self {
        case .youtube: "YouTube Music"
        case .spotify: "Spotify"
        case .lastfm: "Last.fm"
        }
    }

    var icon: String {
        switch self {
        case .youtube: "play.circle"
        case .spotify: "waveform.circle"
        case .lastfm: "dot.radiowaves.left.and.right"
        }
    }

    var about: String {
        switch self {
        case .youtube: "Your playlists and your own recommendations"
        case .spotify: "Your playlists, played from YouTube Music"
        case .lastfm: "Keeps a record of what you play"
        }
    }

    /// Where the service signs people in, as on the desktop (`Service::sign_in_url`).
    var page: URL? {
        switch self {
        case .youtube: URL(string: "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F")
        case .spotify: URL(string: "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F")
        case .lastfm: nil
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
        case .lastfm: return false
        }
    }
}

private struct Login: Decodable {
    var name: String
    /// The service ended it, so it has to be done again.
    var expired: Bool
}

private struct Logins: Decodable {
    var youtube: Login?
    var spotify: Login?
    var lastfm: Login?
    var lastfmKey: Bool

    subscript(_ account: Account) -> Login? {
        switch account {
        case .youtube: youtube
        case .spotify: spotify
        case .lastfm: lastfm
        }
    }
}

/// Offers to sign in at the first start, and keeps private plays from Last.fm.
struct AccountsStart: ViewModifier {
    @Environment(Library.self) private var library
    @AppStorage("askedToSignIn") private var asked = false
    @State private var asking = false

    func body(content: Content) -> some View {
        content
            .onAppear {
                asking = !asked
                asked = true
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
            }
    }
}

struct SignInView: View {
    @AppStorage("signIns") private var signIns = 0
    @State private var logins: Logins?
    @State private var page: Account?
    @State private var approval: URL?
    @State private var busy: Account?
    /// What went wrong, shown in the service's own row: the keyboard can hide the rest.
    @State private var problems: [Account: String] = [:]
    @State private var enteringKey = false
    @State private var key = ""
    @State private var secret = ""

    var body: some View {
        Form {
            Section {
                row(.youtube)
                row(.spotify)
            } footer: {
                Text("You sign in on the service's own page, which closes by itself. Anora never sees your password.")
            }
            Section {
                row(.lastfm)
                if enteringKey { keyFields }
            } footer: {
                Text("Last.fm needs a free API key of your own. You only enter it once.")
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
                Button(account == .lastfm ? "Connect" : "Sign In") { start(account) }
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

    private func start(_ account: Account) {
        problems[account] = nil
        if account != .lastfm {
            page = account
        } else if logins?.lastfmKey == true, !enteringKey {
            // The fields come up as well, in case the kept key is wrong.
            connect()
            enteringKey = true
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
        if videoId.hasPrefix("spotify:") { return URL(string: "https://open.spotify.com/track/\(videoId.dropFirst(8))") }
        return URL(string: "https://music.youtube.com/watch?v=\(videoId)")
    }
}
