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
    let folder: URL
    let renderer: URL
    @Published var song = Song()
    @Published var tracks: [URL] = []
    @Published var selection = Set<URL>()
    @Published var albums: [String] = []
    @Published var shelf = "Glass Orchard"
    @Published var albumMode = true
    @Published var plan = """
    First Light | Sparse harmonic intro, slowly build | 96
    Low Tide | Interlocking muted guitars and bass | 110
    Poolside | Bright syncopated chorus, layered hooks | 126
    Rip Current | Driving double-time breakdown | 146
    Night Swim | Dreamy half-time groove | 88
    Afterglow | Reprise the opening textures, warm finale | 108
    """
    var queue: [Song] = []
    var total = 0
    var destination: URL!
    var cancelled = false
    var chosen: [URL] { tracks.filter { selection.contains($0) } }
    var lines: [String] { plan.components(separatedBy: .newlines).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty } }
    var base: URL { shelf.isEmpty ? folder : folder.appendingPathComponent(shelf) }

    @Published var status = "Ready to compose"
    @Published var running = false
    @Published var player: AVAudioPlayer?
    var process: Process?
    var log: URL?
    var started = Date()

    init(folder: URL = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music/Tune Drift"),
         renderer: URL = Bundle.main.url(forResource: "render", withExtension: "py")!) {
        self.folder = folder
        self.renderer = renderer
        refresh()
    }

    func refresh() {
        let fm = FileManager.default
        let children = (try? fm.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)) ?? []
        albums = children.filter { (try? $0.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true }
            .map { $0.lastPathComponent }.sorted()
        if !albums.contains(shelf) { shelf = "" }
        tracks = ((try? fm.contentsOfDirectory(at: base, includingPropertiesForKeys: nil)) ?? [])
            .filter { $0.pathExtension.lowercased() == "mp3" }
            .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
        selection.formIntersection(tracks)
        if selection.isEmpty, let first = tracks.first { selection = [first] }
    }

    func generate() {
        guard !running else { return }
        cancelled = false
        destination = folder
        queue = [song]
        if albumMode {
            let name = song.title.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.hasPrefix("."), !name.contains("/"), !name.isEmpty, (1...30).contains(lines.count) else {
                status = "Choose an album name without slashes and enter 1–30 tracks."
                return
            }
            let verses = song.lyrics.components(separatedBy: "\n---\n")
            if !song.lyrics.isEmpty && (verses.count != lines.count || verses.contains(where: { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty })) {
                status = "Separate each song’s lyrics with a line containing ---"
                return
            }
            queue = []
            for (i,line) in lines.enumerated() {
                let parts = line.components(separatedBy: "|").map { $0.trimmingCharacters(in: .whitespaces) }
                let tempo = parts.count > 2 ? Int(parts[2]) : song.bpm
                guard parts.count <= 3, !parts[0].isEmpty, let tempo, (40...220).contains(tempo) else {
                    status = "Check track \(i+1). Use Title | Direction | BPM (40–220)."
                    return
                }
                var track = song
                track.title = String(format: "%02d ", i+1) + parts[0]
                track.prompt += " " + (parts.count > 1 ? parts[1] : parts[0])
                track.seed = (song.seed + i) % 2147483648
                track.bpm = tempo
                track.lyrics = song.lyrics.isEmpty ? "" : verses[i]
                queue.append(track)
            }
            var suffix = 1
            destination = folder.appendingPathComponent(name)
            while FileManager.default.fileExists(atPath: destination.path) {
                suffix += 1
                destination = folder.appendingPathComponent("\(name) (\(suffix))")
            }
            do {
                try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: true)
                try JSONEncoder().encode(queue).write(to: destination.appendingPathComponent("album.json"))
            } catch { status = error.localizedDescription; return }
        }
        total = queue.count
        renderNext()
    }

    func renderNext() {
        let track = queue.removeFirst()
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
            try JSONEncoder().encode(track).write(to: input)
            try Data().write(to: output)
            log = output
            let handle = try FileHandle(forWritingTo: output)
            job.standardOutput = handle
            job.standardError = handle
            job.arguments = [renderer.path, input.path, destination.path]
            job.terminationHandler = { child in
                DispatchQueue.main.async {
                    try? FileManager.default.removeItem(at: input)
                    self.running = false
                    self.process = nil
                    self.shelf = self.destination == self.folder ? "" : self.destination.lastPathComponent
                    self.refresh()
                    if child.terminationStatus == 0 {
                        self.selection = Set(self.tracks.filter { $0.deletingPathExtension().lastPathComponent.hasSuffix(" - \(track.seed)") })
                        self.status = "Saved to Music / Tune Drift"
                        self.song.seed = Int.random(in: 1...99999999)
                        try? FileManager.default.removeItem(at: output)
                        self.log = nil
                        if !self.cancelled && !self.queue.isEmpty {
                            self.renderNext()
                        } else if self.total > 1 {
                            self.status = self.cancelled ? "Album stopped" : "Album saved · \(self.total) tracks"
                        }
                    } else {
                        self.status = child.terminationReason == .uncaughtSignal ? "Render stopped" : "Render failed. Open the log for details."
                    }
                }
            }
            try job.run()
            process = job
            started = Date()
            running = true
            status = "Rendering \(total - queue.count) of \(total) · \(track.title)"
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

    func upload(_ files: [URL]) {
        player?.stop()
        objectWillChange.send()
        let url = URL(string: "https://audius.co/upload")!
        let desktop = NSWorkspace.shared
        let reveal = { desktop.activateFileViewerSelecting(files) }
        if let chrome = desktop.urlForApplication(withBundleIdentifier: "com.google.Chrome") {
            desktop.open([url], withApplicationAt: chrome, configuration: .init()) { _,_ in
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { reveal() }
            }
        } else { desktop.open(url); reveal() }
        status = "Drag the selected audio into Audius and publish as @swimclub."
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
                Picker("Project", selection: $model.albumMode) {
                    Text("Album").tag(true)
                    Text("Single").tag(false)
                }.pickerStyle(.segmented).labelsHidden().disabled(model.running)
                TextField(model.albumMode ? "Album title" : "Track title", text: $model.song.title).font(.title2.bold()).textFieldStyle(.plain)
                label("Sound & arrangement")
                TextEditor(text: $model.song.prompt).font(.body).frame(height: 84).padding(6)
                    .scrollContentBackground(.hidden).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
                if model.albumMode {
                    HStack { label("Tracklist · \(model.lines.count)"); Spacer(); Text("Title | Direction | BPM").font(.caption).foregroundStyle(.secondary) }
                    TextEditor(text: $model.plan).font(.system(size: 12, design: .monospaced)).frame(height: 116)
                        .scrollContentBackground(.hidden).padding(7).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
                }
                Picker("Arrangement", selection: $vocals) {
                    Text("Instrumental").tag(false)
                    Text("English vocals").tag(true)
                }.labelsHidden().pickerStyle(.segmented)
                if vocals {
                    label(model.albumMode ? "Lyrics · separate songs with --- on its own line" : "Your lyrics")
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
                    HStack { ProgressView().controlSize(.small); Button("Stop render") { model.cancelled = true; model.process?.terminate() } }
                } else {
                    Button {
                        if !vocals { model.song.lyrics = "" }
                        model.generate()
                    } label: {
                        Label(model.albumMode ? "Generate album · \(model.lines.count) tracks" : "Generate song", systemImage: "waveform").font(.headline).frame(maxWidth: .infinity).padding(7)
                    }.buttonStyle(.plain).foregroundStyle(.black).padding(.vertical, 5)
                        .background(aqua, in: Capsule())
                        .disabled([model.song.title, model.song.prompt, vocals ? model.song.lyrics : "ok"].contains {
                            $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        } || !(0...2147483647).contains(model.song.seed))
                }
                Text("ACE-Step 1.5 XL Turbo   ·   MLX 1.7B   ·   8 steps   ·   4/4").font(.caption.monospaced()).foregroundStyle(.secondary)
            }.padding(28).frame(minWidth: 530)
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    Text("Recordings").font(.title2.bold())
                    Spacer()
                    Button { model.refresh() } label: { Image(systemName: "arrow.clockwise") }
                }
                Picker("Library", selection: $model.shelf) {
                    Text("Singles").tag("")
                    ForEach(model.albums, id: \.self) { Text($0).tag($0) }
                }.labelsHidden().onChange(of: model.shelf) { _,_ in model.refresh() }
                HStack {
                    label("\(model.selection.count) of \(model.tracks.count) selected")
                    Spacer()
                    Button("Select all") { model.selection = Set(model.tracks) }
                }
                if model.tracks.isEmpty {
                    Spacer()
                    Text("Your finished songs will appear here.").foregroundStyle(.secondary)
                    Spacer()
                } else {
                    List(model.tracks, id: \.self, selection: $model.selection) { file in
                        HStack {
                            if let image = NSImage(contentsOf: file.deletingPathExtension().appendingPathExtension("jpg")) {
                                Image(nsImage: image).resizable().frame(width: 32, height: 32).clipShape(RoundedRectangle(cornerRadius: 5))
                            } else { Image(systemName: "waveform") }
                            Text(file.deletingPathExtension().lastPathComponent)
                        }
                            .lineLimit(2).padding(.vertical, 6).tag(file).onDrag { NSItemProvider(object: file as NSURL) }
                    }.scrollContentBackground(.hidden)
                    .onChange(of: model.selection) { _,_ in model.player?.stop(); model.player = nil }
                }
                if let file = model.chosen.first {
                    Divider()
                    Text(model.selection.count > 1 ? "Preview · " + file.lastPathComponent : file.lastPathComponent).font(.headline).lineLimit(2)
                    HStack {
                        TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                            Button(model.player?.isPlaying == true ? "Pause" : "Play") { model.preview(file) }
                        }
                        Button("Finder") { NSWorkspace.shared.activateFileViewerSelecting(model.chosen) }
                        Button("Reuse settings") {
                            do {
                                model.song = try JSONDecoder().decode(Song.self, from: Data(contentsOf: file.deletingPathExtension().appendingPathExtension("json")))
                                model.albumMode = false
                                vocals = !model.song.lyrics.isEmpty
                            } catch { model.status = "No settings for this recording." }
                        }.disabled(model.running)
                    }
                    Button { upload = true } label: {
                        Label("Upload \(model.selection.count) on Audius", systemImage: "arrow.up.right.square").frame(maxWidth: .infinity)
                    }.controlSize(.large)
                    .alert("Open Audius and Finder?", isPresented: $upload) {
                        Button("Continue") { model.upload(model.chosen) }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text("Drag the selected files onto the upload page. Check that you’re signed in as @swimclub, then review the title, artwork and public visibility before publishing.")
                    }
                }
                Link("Visit @swimclub ↗", destination: URL(string: "https://audius.co/swimclub")!)
            }.padding(22).frame(width: 312).frame(maxHeight: .infinity).background(.white.opacity(0.045))
        }.frame(minHeight: 755).background(Color(red: 0.045, green: 0.095, blue: 0.12))
        .tint(aqua).preferredColorScheme(.dark)
    }
}

#if !STUDIO_TEST
@main struct TuneDriftStudio: App {
    var body: some Scene {
        Window("Tune Drift Studio", id: "studio") { Desk() }.windowResizability(.contentMinSize)
    }
}
#endif
