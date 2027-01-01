import SwiftUI

/// The listener's own Navidrome server: where to add it, and its music once it is there.
struct NavidromeView: View {
    @State private var login: Login?
    @State private var asked = false
    @State private var visit = 0
    @State private var server = ""
    @State private var user = ""
    @State private var password = ""
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        Group {
            if !asked {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let login {
                FinderView(cmd: "navidrome_search", prompt: "Search Your Server") { shelves }
                    .id(visit)
                    .toolbar {
                        Menu("Server", systemImage: "ellipsis") {
                            Section(login.name) {
                                Button("Refresh", systemImage: "arrow.clockwise") { visit += 1 }
                                Button("Disconnect", systemImage: "xmark", role: .destructive) {
                                    run { let _: Nothing? = try await Core.call(Command(cmd: "sign_out", account: Account.navidrome.rawValue)) }
                                }
                            }
                        }
                    }
            } else {
                form
            }
        }
        .navigationTitle("Navidrome")
        .task { await refresh() }
    }

    private var shelves: some View {
        Loading { try await Core.page(Command(cmd: "navidrome")) as HomePage } content: { home in
            let shelves = home.shelves.music
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 30) {
                    ForEach(Array(shelves.enumerated()), id: \.offset) { ShelfView(shelf: $1) }
                }
                .padding(.vertical, 12)
            }
            .overlay {
                if shelves.isEmpty { ContentUnavailableView("No Music", systemImage: "server.rack", description: Text("Your server has no music yet.")) }
            }
        }
    }

    private var form: some View {
        Form {
            Section {
                TextField("Server address", text: $server).textContentType(.URL).keyboardType(.URL).accessibilityIdentifier("navidrome-server")
                TextField("Username", text: $user).textContentType(.username)
                SecureField("Password", text: $password).textContentType(.password).submitLabel(.go).onSubmit(connect)
            } footer: {
                Text("For example 192.168.1.5:4533, or your server's web address. Anora keeps a sign-in token, not your password.")
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            Section {
                Button("Connect", action: connect).disabled(server.isEmpty || user.isEmpty || busy)
            } footer: {
                if let problem {
                    Text(problem).foregroundStyle(.red)
                    // The very first try fails while iPhone is still asking.
                    Text("If your iPhone asked to find devices on your network, allow it, then tap Connect again. It is also in Settings > Privacy & Security > Local Network.")
                }
            }
        }
    }

    private func connect() {
        guard !server.isEmpty, !user.isEmpty, !busy else { return }
        run {
            let command = Command(cmd: "navidrome_connect", server: server.trimmingCharacters(in: .whitespaces), user: user.trimmingCharacters(in: .whitespaces), password: password)
            password = ""
            let _: String = try await Core.page(command)
        }
    }

    private func run(_ work: @escaping () async throws -> Void) {
        problem = nil
        busy = true
        Task {
            do { try await work() } catch { problem = error.localizedDescription }
            await refresh()
            busy = false
        }
    }

    private func refresh() async {
        let logins: Logins? = try? await Core.page(Command(cmd: "accounts"))
        login = logins?.navidrome.flatMap { $0.expired ? nil : $0 }
        asked = true
    }
}
