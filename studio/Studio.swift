import SwiftUI
import AVFoundation

enum Engine: String, Codable {
    case flash, step
}

struct Song: Codable {
    // Older settings have no engine field and belong to ACE-Step.
    var engine: Engine? = .flash
    var title = "Deep End"
    var prompt = "Technical clean electric guitar, two-hand tapping, bright harmonics and syncopated hybrid picking over punchy trap drums. Warm melodic bass, intricate verses, expansive final chorus, clean studio mix."
    var lyrics = ""
    var language: String?
    var key = "E minor"
    var bpm = 120
    var duration = 120
    var seed = Int.random(in: 1...99999999)
}

enum AlbumPlan {
    struct Invalid: LocalizedError {
        let errorDescription: String?
        init(_ message: String) { errorDescription = message }
    }

    static func seconds(_ value: String) -> Int? {
        let parts = value.components(separatedBy: ":")
        if parts.count == 1 { return Int(value) }
        guard parts.count == 2, let m = Int(parts[0]), (0...5).contains(m),
              parts[1].count == 2, let s = Int(parts[1]), (0...60).contains(s) else { return nil }
        return m * 60 + s
    }

    static func make(_ base: Song, lines: [String], dynamic: Bool) throws -> [Song] {
        let verses = base.lyrics.components(separatedBy: "\n---\n")
        if !base.lyrics.isEmpty && (verses.count != lines.count || verses.contains(where: { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty })) {
            throw Invalid("Separate each song’s lyrics with a line containing ---")
        }
        guard (1...30).contains(lines.count) else { throw Invalid("Enter 1–30 tracks.") }
        // A brisk opening, room for a ballad, a sprint, then a longer closing track.
        let pace = [1.12, 0.91, 1.04, 0.74, 1.25, 0.97, 1.16, 0.84]
        let span = [0.76, 1.14, 0.94, 1.26, 0.63, 1.04, 0.89, 1.33]
        return try lines.enumerated().map { i, line in
            let fields = line.components(separatedBy: "|").map { $0.trimmingCharacters(in: .whitespaces) }
            func field(_ n: Int) -> String { fields.indices.contains(n) ? fields[n] : "" }
            func vary(_ value: Int, _ pattern: [Double], _ limits: ClosedRange<Int>) -> Int {
                guard dynamic && lines.count > 1 else { return value }
                let slot = i == lines.count - 1 && lines.count > 2 ? 7 : i % 7
                // The same album seed always previews the same timing.
                let variation = (base.seed % 997 + (i+1) * 137 + value * 17) % 101
                let factor = pattern[slot] + Double(variation - 50) / 1000
                let raw = Int((Double(value) * factor).rounded())
                return min(limits.upperBound, max(limits.lowerBound, raw))
            }
            let bpm = field(2).isEmpty ? vary(base.bpm, pace, 40...220) : Int(field(2))
            let length = field(3).isEmpty ? vary(base.duration, span, 30...300) : seconds(field(3))
            guard fields.count <= 6, !field(0).isEmpty, let bpm, (40...220).contains(bpm),
                  let length, (30...300).contains(length) else {
                throw Invalid("Check track \(i+1). Enter 40–220 BPM and 0:30–5:00.")
            }
            var song = base
            song.title = String(format: "%02d ", i+1) + field(0)
            song.prompt += " " + (field(1).isEmpty ? field(0) : field(1))
            song.bpm = bpm
            song.duration = length
            if !field(4).isEmpty {
                guard field(4).range(of: #"^(?:[A-G]|[ACDFG]#) (major|minor)$"#, options: .regularExpression) != nil else {
                    throw Invalid("Check the key on track \(i+1). Try E minor.")
                }
                song.key = field(4)
            }
            if !field(5).isEmpty {
                guard ["en", "es"].contains(field(5)) else {
                    throw Invalid("Check track \(i+1). Use en or es for vocals.")
                }
                song.language = field(5)
            }
            song.seed = (base.seed + i) % 2147483648
            song.lyrics = base.lyrics.isEmpty ? "" : verses[i]
            return song
        }
    }
}

enum TrackRating: String, CaseIterable {
    case good = "Good", bad = "Bad"
    var icon: String { self == .good ? "hand.thumbsup" : "hand.thumbsdown" }
    var color: Color { self == .good ? .mint : .pink }
}

@MainActor final class Studio: ObservableObject {
    private let preferences: UserDefaults
    @Published private var ratings: [String: String]
    func rating(for file: URL) -> TrackRating? {
        ratings[file.standardizedFileURL.path].flatMap(TrackRating.init(rawValue:))
    }

    func toggle(_ rating: TrackRating, for file: URL) {
        let key = file.standardizedFileURL.path
        ratings[key] = ratings[key] == rating.rawValue ? nil : rating.rawValue
        preferences.set(ratings, forKey: "trackRatings")
    }
    let folder: URL
    let renderer: URL
    @Published var song = Song()
    @Published var tracks: [URL] = []
    @Published var selection = Set<URL>()
    @Published var albums: [String] = []
    @Published var shelf = "Glass Orchard"
    @Published var albumMode = true
    @Published var dynamic = true
    @Published var plan = """
    First Light | Sparse harmonic intro, slowly build
    Low Tide | Interlocking muted guitars and bass
    Poolside | Bright syncopated chorus, layered hooks
    Rip Current | Driving double-time breakdown
    Night Swim | Dreamy half-time groove
    Afterglow | Reprise the opening textures, warm finale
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
         renderer: URL = Bundle.main.url(forResource: "render", withExtension: "py")!,
         preferences: UserDefaults = .standard) {
        self.preferences = preferences
        ratings = preferences.dictionary(forKey: "trackRatings") as? [String: String] ?? [:]
        if let album = preferences.string(forKey: "selectedLibrary") { shelf = album }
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
            do {
                queue = try AlbumPlan.make(song, lines: lines, dynamic: dynamic)
            } catch { status = error.localizedDescription; return }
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
        let home = FileManager.default.homeDirectoryForCurrentUser
        if track.engine == .flash {
            job.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
        } else {
            let root = home.appendingPathComponent("ACE-Step-1.5")
            job.currentDirectoryURL = root
            job.executableURL = root.appendingPathComponent(".venv/bin/python")
        }
        var env = ProcessInfo.processInfo.environment
        env["PATH"] = home.path + "/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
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
                        self.status = self.cancelled || child.terminationReason == .uncaughtSignal ? "Render stopped" : "Render failed. Open the log for details."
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

    func loadPreview(_ file: URL?) {
        player?.stop()
        player = nil
        guard let file else { return }
        do { player = try AVAudioPlayer(contentsOf: file) }
        catch { status = error.localizedDescription }
    }

    func seek(to seconds: TimeInterval) {
        guard let player, seconds.isFinite else { return }
        player.currentTime = min(max(0, seconds), player.duration)
    }

    func preview(_ file: URL) {
        if player?.url != file { loadPreview(file) }
        guard let player else { return }
        if player.isPlaying {
            player.pause()
        } else {
            if player.currentTime >= player.duration { player.currentTime = 0 }
            if !player.play() { status = "Couldn’t start playback." }
        }
        objectWillChange.send()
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

struct PreviewScrubber: View {
    let player: AVAudioPlayer
    let seek: (TimeInterval) -> Void

    private func time(_ seconds: TimeInterval) -> String {
        let whole = max(0, Int(seconds))
        return String(format: "%d:%02d", whole / 60, whole % 60)
    }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.15)) { _ in
            let duration = player.duration
            let position = min(player.currentTime, duration)
            HStack(spacing: 8) {
                Text(time(position))
                Slider(value: Binding(get: { player.currentTime }, set: seek),
                       in: 0...duration) { Text("Playback position") }
                    .labelsHidden()
                    .accessibilityValue("\(time(position)) of \(time(duration))")
                Text(time(duration.rounded())).foregroundStyle(.secondary)
            }.font(.caption.monospacedDigit())
        }
    }
}

struct Desk: View {
    @StateObject private var model = Studio()
    @State private var arrangement = ""
    private var vocals: Bool { !arrangement.isEmpty }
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
                    HStack { label("Tracklist · \(model.lines.count)"); Spacer(); Text("Title | Notes | BPM | m:ss | Key | en/es").font(.caption).foregroundStyle(.secondary) }
                    TextEditor(text: $model.plan).font(.system(size: 12, design: .monospaced)).frame(height: 106)
                        .scrollContentBackground(.hidden).padding(7).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
                    HStack {
                        Toggle("Vary tempo and length", isOn: $model.dynamic).toggleStyle(.switch).controlSize(.small)
                        Spacer()
                        if let jobs = try? AlbumPlan.make(model.song, lines: model.lines, dynamic: model.dynamic) {
                            let total = jobs.reduce(0) { $0 + $1.duration }
                            Text(String(format: "%d:%02d total", total/60, total%60)).monospacedDigit()
                            Menu("Track times") {
                                ForEach(jobs, id: \.seed) { job in
                                    Text(String(format: "%@   %d BPM   %d:%02d   %@", job.title, job.bpm, job.duration/60, job.duration%60, job.key))
                                }
                            }.fixedSize()
                        } else {
                            Text("Check tracklist or lyrics").foregroundStyle(.orange).font(.caption)
                        }
                    }.help("Blank BPM and length fields follow the album arc. Enter explicit values to override them.")
                }
                Picker("Arrangement", selection: $arrangement) {
                    Text("Instrumental").tag("")
                    Text("English vocals").tag("en")
                    Text("Spanish vocals").tag("es")
                }.labelsHidden().pickerStyle(.segmented)
                if vocals {
                    label(model.albumMode ? "Lyrics · separate songs with --- on its own line" : "Your lyrics")
                    TextEditor(text: $model.song.lyrics).frame(height: 65).padding(5)
                        .scrollContentBackground(.hidden).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 8))
                }
                HStack(spacing: 18) {
                    VStack(alignment: .leading) {
                        label(model.albumMode ? "Base tempo" : "Tempo")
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
                    label(model.albumMode ? "Base length" : "Length")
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
                        model.song.language = vocals ? arrangement : nil
                        model.generate()
                    } label: {
                        Label(model.albumMode ? "Generate album · \(model.lines.count) tracks" : "Generate song", systemImage: "waveform").font(.headline).frame(maxWidth: .infinity).padding(7)
                    }.buttonStyle(.plain).foregroundStyle(.black).padding(.vertical, 5)
                        .background(aqua, in: Capsule())
                        .disabled([model.song.title, model.song.prompt, vocals ? model.song.lyrics : "ok"].contains {
                            $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        } || !(0...2147483647).contains(model.song.seed))
                }
                HStack {
                    Picker("Engine", selection: Binding(get: { model.song.engine ?? .step },
                                                         set: { model.song.engine = $0 })) {
                        Text("ACE Music V1 Flash").tag(Engine.flash)
                        Text("ACE-Step 1.5 XL Turbo").tag(Engine.step)
                    }.fixedSize().disabled(model.running)
                    Spacer()
                    if model.song.engine == .flash {
                        Link("ACE Music", destination: URL(string: "https://acemusic.ai")!)
                    }
                    Text("Local · MLX · 4/4").foregroundStyle(.secondary)
                }.font(.caption)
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
                }.labelsHidden().onChange(of: model.shelf) { _, album in
                    UserDefaults.standard.set(album, forKey: "selectedLibrary")
                    model.refresh()
                }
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
                            if let image = NSImage(contentsOf: file.deletingPathExtension().appendingPathExtension("jpg"))
                                ?? NSImage(contentsOf: file.deletingLastPathComponent().appendingPathComponent("cover.jpg")) {
                                Image(nsImage: image).resizable().frame(width: 32, height: 32).clipShape(RoundedRectangle(cornerRadius: 5))
                            } else { Image(systemName: "waveform") }
                            Text(file.deletingPathExtension().lastPathComponent)
                            if let rating = model.rating(for: file) {
                                Spacer(minLength: 2)
                                Image(systemName: rating.icon + ".fill")
                                    .foregroundStyle(rating.color).accessibilityLabel(rating.rawValue)
                            }
                        }
                            .lineLimit(2).padding(.vertical, 6).tag(file).onDrag { NSItemProvider(object: file as NSURL) }
                    }.scrollContentBackground(.hidden)
                }
                if let file = model.chosen.first {
                    Divider()
                    Text(model.selection.count > 1 ? "Preview · " + file.lastPathComponent : file.lastPathComponent).font(.headline).lineLimit(2)
                    if let player = model.player, player.duration > 0 {
                        PreviewScrubber(player: player, seek: model.seek)
                    }
                    HStack {
                        ForEach(TrackRating.allCases, id: \.rawValue) { rating in
                            let active = model.rating(for: file) == rating
                            Button { model.toggle(rating, for: file) } label: {
                                Label(rating.rawValue, systemImage: rating.icon + (active ? ".fill" : ""))
                                    .frame(maxWidth: .infinity)
                                    .foregroundStyle(active ? rating.color : Color.primary)
                            }
                            .accessibilityValue(active ? "Selected" : "Unselected")
                            .help(active ? "Clear rating" : "Mark the preview track as " + rating.rawValue)
                        }
                    }
                    HStack {
                        TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                            Button(model.player?.isPlaying == true ? "Pause" : "Play") { model.preview(file) }
                        }
                        Button("Finder") { NSWorkspace.shared.activateFileViewerSelecting(model.chosen) }
                        Button("Reuse settings") {
                            do {
                                model.song = try JSONDecoder().decode(Song.self, from: Data(contentsOf: file.deletingPathExtension().appendingPathExtension("json")))
                                model.albumMode = false
                                arrangement = model.song.lyrics.isEmpty ? "" : (model.song.language ?? "en")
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
        .onChange(of: model.chosen.first, initial: true) { _, file in model.loadPreview(file) }
    }
}

#if !STUDIO_TEST
@main struct TuneDriftStudio: App {
    var body: some Scene {
        Window("Tune Drift Studio", id: "studio") { Desk() }.windowResizability(.contentMinSize)
    }
}
#endif
