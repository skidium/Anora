import SwiftUI

/// A computer on this Wi-Fi with Anora open, or one paired before.
struct Device: Decodable, Identifiable, Equatable {
    var id: String
    var name: String
    var paired: Bool
    var near: Bool
    var active: Bool
    /// The song it plays.
    var playing: String?
}

/// Where the music plays: this phone and its headphones, or a computer.
struct DevicesView: View {
    @Environment(Player.self) private var player
    @Environment(\.dismiss) private var dismiss
    @State private var devices: [Device] = []
    @State private var looked = false
    /// The one the music is moving to; empty for this phone.
    @State private var moving: String?
    @State private var pairing = false
    /// The one to pair with; typed by hand if there is none.
    @State private var partner: Device?
    @State private var address = ""
    @State private var code = ""
    @State private var problem: String?

    private var here: Bool { player.state.device == nil }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Button { if !here { move(nil) } } label: {
                        row("This iPhone", player.output?.name, "iphone", on: here, busy: moving == "")
                    }
                    if here {
                        Label("AirPlay and Bluetooth", systemImage: "airplay.audio")
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(.rect)
                            // The system's own button does the work, unseen.
                            .overlay { RoutePicker() }
                    }
                }
                Section {
                    ForEach(devices) { device in
                        Button { choose(device) } label: {
                            row(device.name, about(device), "desktopcomputer", on: device.active, busy: moving == device.id)
                        }
                        .swipeActions {
                            if device.paired { Button("Forget", role: .destructive) { forget(device) } }
                        }
                    }
                    if looked, !devices.contains(where: \.near) {
                        Button("Enter an Address") { pair(nil) }
                    }
                } header: {
                    HStack {
                        Text("Computers")
                        if !looked { ProgressView() }
                    }
                } footer: {
                    Text("To add a computer, click the devices button in Anora's player on it, then Add a Phone. Both need the same Wi-Fi.")
                }
            }
            .navigationTitle("Play On")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .tint(.primary)
        .presentationDetents([.medium, .large])
        .task {
            await load(look: false)
            while !Task.isCancelled {
                await load(look: true)
                looked = true
                try? await Task.sleep(for: .seconds(3))
            }
        }
        .alert(partner.map { "Connect to \($0.name)" } ?? "Connect to a Computer", isPresented: $pairing) {
            if partner == nil { TextField("Address, like 192.168.1.20", text: $address).keyboardType(.decimalPad) }
            TextField("Code from the computer", text: $code).textInputAutocapitalization(.characters).autocorrectionDisabled()
            Button("Cancel", role: .cancel) {}
            Button("Connect", action: connect)
        }
        .alert("Anora", isPresented: Binding { problem != nil } set: { if !$0 { problem = nil } }) {
            Button("OK") {}
        } message: {
            Text(problem ?? "")
        }
    }

    private func row(_ name: String, _ about: String?, _ icon: String, on: Bool, busy: Bool) -> some View {
        HStack {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name)
                    if let about { Text(about).font(.footnote).foregroundStyle(.secondary) }
                }
            } icon: {
                Image(systemName: icon)
            }
            Spacer()
            if busy { ProgressView() } else if on { Image(systemName: "checkmark").fontWeight(.semibold) }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func about(_ device: Device) -> String? {
        if !device.paired { return "Tap to connect" }
        if !device.near { return "Not found. Open Anora on it" }
        return device.playing.map { "Playing \($0)" }
    }

    private func load(look: Bool) async {
        let found: [Device]? = try? await Core.call(Command(cmd: "devices", look: look))
        if let found, found != devices { devices = found }
    }

    private func choose(_ device: Device) {
        if !device.paired { pair(device) } else if !device.active { move(device.id) }
    }

    private func move(_ id: String?) {
        guard moving == nil else { return }
        moving = id ?? ""
        Task {
            do { let _: Nothing? = try await Core.call(Command(cmd: "play_on", id: id)) } catch { problem = error.localizedDescription }
            await load(look: false)
            moving = nil
        }
    }

    private func pair(_ device: Device?) {
        partner = device
        code = ""
        pairing = true
    }

    private func connect() {
        // Some keyboards write a comma where the dot goes.
        let id = partner?.id ?? address.replacingOccurrences(of: ",", with: ".")
        Task {
            do { let _: Nothing? = try await Core.call(Command(cmd: "pair", id: id, code: code)) } catch { problem = error.localizedDescription }
            await load(look: false)
        }
    }

    private func forget(_ device: Device) {
        Task {
            let _: Nothing? = try? await Core.call(Command(cmd: "forget_device", id: device.id))
            await load(look: false)
        }
    }
}
