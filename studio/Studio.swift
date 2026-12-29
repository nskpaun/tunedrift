import SwiftUI
import AVFoundation

struct Song: Codable {
    var title = "Deep End"
    var prompt = "Technical clean electric guitar, two-hand tapping, bright harmonics and syncopated hybrid picking over punchy trap drums. Warm melodic bass, intricate verses, expansive final chorus, clean studio mix."
    var lyrics = ""
    var key = "E minor"
    var bpm = 120
    var duration = 120
    var seed = Int.random(in: 1...99999999)
}

@MainActor final class Studio: ObservableObject {
    let folder = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music/Tune Drift")
    @Published var song = Song()
    @Published var tracks: [URL] = []
    @Published var selection: URL?
    @Published var status = "Ready to compose"
    @Published var running = false
    @Published var player: AVAudioPlayer?
    var process: Process?
    var log: URL?
    var started = Date()

    init() { refresh() }

    func refresh() {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.creationDateKey])) ?? []
        tracks = files.filter { $0.pathExtension == "mp3" }.sorted {
            func date(_ url: URL) -> Date {
                (try? url.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast
            }
            return date($0) > date($1)
        }
        if selection == nil { selection = tracks.first }
    }

    func generate() {
        guard !running else { return }
        let job = Process()
        let root = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("ACE-Step-1.5")
        job.currentDirectoryURL = root
        job.executableURL = root.appendingPathComponent(".venv/bin/python")
        var env = ProcessInfo.processInfo.environment
        env["PATH"] = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        env["HF_HUB_OFFLINE"] = "1"
        job.environment = env
        let id = UUID().uuidString
        let input = folder.appendingPathComponent(".\(id).json")
        let output = folder.appendingPathComponent(".\(id).log")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try JSONEncoder().encode(song).write(to: input)
            try Data().write(to: output)
            log = output
            let handle = try FileHandle(forWritingTo: output)
            job.standardOutput = handle
            job.standardError = handle
            job.arguments = [Bundle.main.url(forResource: "render", withExtension: "py")!.path, input.path, folder.path]
            job.terminationHandler = { child in
                DispatchQueue.main.async {
                    try? FileManager.default.removeItem(at: input)
                    self.running = false
                    self.process = nil
                    self.refresh()
                    if child.terminationStatus == 0 {
                        self.selection = self.tracks.first
                        self.status = "Saved to Music / Tune Drift"
                        self.song.seed = Int.random(in: 1...99999999)
                        try? FileManager.default.removeItem(at: output)
                        self.log = nil
                    } else {
                        self.status = child.terminationReason == .uncaughtSignal ? "Render stopped" : "Render failed. Open the log for details."
                    }
                }
            }
            try job.run()
            process = job
            started = Date()
            running = true
            status = "Rendering locally"
        } catch {
            try? FileManager.default.removeItem(at: input)
            status = error.localizedDescription
        }
    }

    func preview(_ file: URL) {
        if player?.isPlaying == true { player?.pause(); objectWillChange.send(); return }
        do {
            if player?.url != file { player = try AVAudioPlayer(contentsOf: file) }
            player?.play()
            objectWillChange.send()
        } catch { status = error.localizedDescription }
    }

    func upload(_ file: URL) {
        player?.stop()
        objectWillChange.send()
        let url = URL(string: "https://audius.co/upload")!
        let desktop = NSWorkspace.shared
        let reveal = { desktop.activateFileViewerSelecting([file]) }
        if let chrome = desktop.urlForApplication(withBundleIdentifier: "com.google.Chrome") {
            desktop.open([url], withApplicationAt: chrome, configuration: .init()) { _,_ in
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { reveal() }
            }
        } else { desktop.open(url); reveal() }
        status = "Drag the selected MP3 into Audius and publish as @swimclub."
    }
}

struct Desk: View {
    @StateObject private var model = Studio()
    @State private var vocals = false
    @State private var upload = false
    let aqua = Color(red: 0.31, green: 0.91, blue: 0.85)

    func label(_ name: String) -> some View {
        Text(name.uppercased()).font(.caption.bold()).tracking(1.4).foregroundStyle(.secondary)
    }

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 15) {
                HStack {
                    Image(systemName: "waveform").font(.title).foregroundStyle(aqua)
                    Text("Tune Drift").font(.title.bold())
                    Spacer()
                    Text("STUDIO").tracking(2).foregroundStyle(aqua).font(.caption.bold())
                }
                Divider()
                TextField("Track title", text: $model.song.title).font(.title2.bold()).textFieldStyle(.plain)
                label("Sound & arrangement")
                TextEditor(text: $model.song.prompt).font(.body).frame(height: 84).padding(6)
                    .scrollContentBackground(.hidden).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
                Picker("Arrangement", selection: $vocals) {
                    Text("Instrumental").tag(false)
                    Text("English vocals").tag(true)
                }.labelsHidden().pickerStyle(.segmented)
                if vocals {
                    label("Your lyrics")
                    TextEditor(text: $model.song.lyrics).frame(height: 65).padding(5)
                        .scrollContentBackground(.hidden).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 8))
                }
                HStack(spacing: 18) {
                    VStack(alignment: .leading) {
                        label("Tempo")
                        Stepper("\(model.song.bpm) BPM", value: $model.song.bpm, in: 40...220)
                    }
                    VStack(alignment: .leading) {
                        label("Key")
                        Picker("Key", selection: $model.song.key) {
                            ForEach(["major", "minor"], id: \.self) { scale in
                                ForEach("C C# D D# E F F# G G# A A# B".components(separatedBy: " "), id: \.self) { note in
                                    Text(note + " " + scale).tag(note + " " + scale)
                                }
                            }
                        }.labelsHidden()
                    }
                    VStack(alignment: .leading) {
                        label("Seed")
                        HStack {
                            TextField("Seed", value: $model.song.seed, format: .number.grouping(.never)).frame(width: 90)
                            Button { model.song.seed = Int.random(in: 1...99999999) } label: { Image(systemName: "dice") }
                        }
                    }
                }
                HStack {
                    label("Length")
                    Slider(value: Binding(get: { Double(model.song.duration) }, set: { model.song.duration = Int($0) }), in: 30...300, step: 5)
                    Text(String(format: "%d:%02d", model.song.duration / 60, model.song.duration % 60)).monospacedDigit()
                }
                Spacer(minLength: 0)
                HStack {
                    Text(model.status).font(.callout).foregroundStyle(.secondary).lineLimit(2)
                    if model.running { Text(model.started, style: .timer).monospacedDigit() }
                    Spacer()
                    if let log = model.log { Button("Log") { NSWorkspace.shared.open(log) } }
                }
                if model.running {
                    HStack { ProgressView().controlSize(.small); Button("Stop render") { model.process?.terminate() } }
                } else {
                    Button {
                        if !vocals { model.song.lyrics = "" }
                        model.generate()
                    } label: {
                        Label("Generate song", systemImage: "waveform").font(.headline).frame(maxWidth: .infinity).padding(7)
                    }.buttonStyle(.plain).foregroundStyle(.black).padding(.vertical, 5)
                        .background(aqua, in: Capsule())
                        .disabled([model.song.title, model.song.prompt, vocals ? model.song.lyrics : "ok"].contains {
                            $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        } || !(0...2147483647).contains(model.song.seed))
                }
                Text("ACE-Step 1.5 XL Turbo   ·   MLX 1.7B   ·   8 steps   ·   4/4").font(.caption.monospaced()).foregroundStyle(.secondary)
            }.padding(28).frame(minWidth: 465)
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    Text("Recordings").font(.title2.bold())
                    Spacer()
                    Button { model.refresh() } label: { Image(systemName: "arrow.clockwise") }
                }
                if model.tracks.isEmpty {
                    Spacer()
                    Text("Your finished songs will appear here.").foregroundStyle(.secondary)
                    Spacer()
                } else {
                    List(model.tracks, id: \.self, selection: $model.selection) { file in
                        Label(file.deletingPathExtension().lastPathComponent, systemImage: "waveform")
                            .lineLimit(2).padding(.vertical, 6).tag(file).onDrag { NSItemProvider(object: file as NSURL) }
                    }.scrollContentBackground(.hidden)
                    .onChange(of: model.selection) { _,_ in model.player?.stop(); model.player = nil }
                }
                if let file = model.selection {
                    Divider()
                    Text(file.lastPathComponent).font(.headline).lineLimit(2)
                    HStack {
                        TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                            Button(model.player?.isPlaying == true ? "Pause" : "Play") { model.preview(file) }
                        }
                        Button("Finder") { NSWorkspace.shared.activateFileViewerSelecting([file]) }
                        Button("Reuse settings") {
                            do {
                                model.song = try JSONDecoder().decode(Song.self, from: Data(contentsOf: file.deletingPathExtension().appendingPathExtension("json")))
                                vocals = !model.song.lyrics.isEmpty
                            } catch { model.status = "No settings for this recording." }
                        }.disabled(model.running)
                    }
                    Button { upload = true } label: {
                        Label("Upload on Audius", systemImage: "arrow.up.right.square").frame(maxWidth: .infinity)
                    }.controlSize(.large)
                    .alert("Open Audius and Finder?", isPresented: $upload) {
                        Button("Continue") { model.upload(file) }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text("Drag the selected MP3 onto the upload page. Check that you’re signed in as @swimclub, then review the title, artwork and public visibility before publishing.")
                    }
                }
                Link("Visit @swimclub ↗", destination: URL(string: "https://audius.co/swimclub")!)
            }.padding(22).frame(width: 312).frame(maxHeight: .infinity).background(.white.opacity(0.045))
        }.frame(minHeight: 660).background(Color(red: 0.045, green: 0.095, blue: 0.12))
        .tint(aqua).preferredColorScheme(.dark)
    }
}

@main struct TuneDriftStudio: App {
    var body: some Scene {
        Window("Tune Drift Studio", id: "studio") { Desk() }.windowResizability(.contentMinSize)
    }
}
