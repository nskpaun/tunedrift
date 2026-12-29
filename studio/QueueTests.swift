import Foundation
import AVFoundation

// Run the real process queue with a lightweight renderer and isolated library.
@main struct QueueTests {
    @MainActor static func main() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        let script = root.appendingPathComponent("test.py")
        try """
        import sys,json,pathlib
        job = json.load(open(sys.argv[1]))
        assert job["engine"] == "flash"
        out = pathlib.Path(sys.argv[2])
        n = int(job['title'][:2])
        assert len(list(out.glob('*.mp3'))) == n-1
        (out / (job['title']+' - '+str(job['seed'])+'.mp3')).touch()
        """.write(to: script, atomically: true, encoding: .utf8)
        var base = Song()
        precondition(base.engine == .flash)
        var old = base
        old.engine = nil
        let legacy = try JSONDecoder().decode(Song.self, from: JSONEncoder().encode(old))
        precondition(legacy.engine == nil)
        old.engine = .step
        let fallback = try AlbumPlan.make(old, lines: ["A", "B"], dynamic: false)
        precondition(fallback.allSatisfy { $0.engine == .step })
        base.seed = 42
        let arc = try AlbumPlan.make(base, lines: ["A", "B", "C", "D", "E", "F"], dynamic: true)
        precondition(Set(arc.map(\.bpm)).count >= 4 && Set(arc.map(\.duration)).count >= 4)
        let same = try AlbumPlan.make(base, lines: ["A", "B", "C", "D", "E", "F"], dynamic: true)
        precondition(arc.map(\.bpm) == same.map(\.bpm) && arc.map(\.duration) == same.map(\.duration))
        let fixed = try AlbumPlan.make(base, lines: ["A", "B"], dynamic: false)
        precondition(fixed.allSatisfy { $0.bpm == 120 && $0.duration == 120 })
        for bad in ["0:29", "5:01", "2:72", "2400", "4.6", "-10", "3:0"] {
            precondition((try? AlbumPlan.make(base, lines: ["Bad | Test || " + bad], dynamic: true)) == nil)
        }
        let mixed = try AlbumPlan.make(base, lines: ["A | Sparse || 1:47 | F# minor", "B || 139 | 205"], dynamic: true)
        precondition(mixed[0].key == "F# minor" && mixed[0].duration == 107)
        precondition(mixed[1].bpm == 139 && mixed[1].duration == 205)
        let suite = UUID().uuidString
        let prefs = UserDefaults(suiteName: suite)!
        defer { prefs.removePersistentDomain(forName: suite) }
        let studio = Studio(folder: root, renderer: script, preferences: prefs)
        let recording = root.appendingPathComponent("silent.wav")
        do {
            let format = AVAudioFormat(standardFormatWithSampleRate: 8000, channels: 1)!
            let samples = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 80000)!
            samples.frameLength = samples.frameCapacity
            samples.floatChannelData![0].update(repeating: 0, count: Int(samples.frameLength))
            let file = try AVAudioFile(forWriting: recording, settings: format.settings)
            try file.write(from: samples)
        }
        studio.loadPreview(recording)
        let player = studio.player!
        player.volume = 0
        studio.seek(to: 3)
        precondition(!player.isPlaying && abs(player.currentTime - 3) < 0.1)
        studio.preview(recording)
        try await Task.sleep(for: .milliseconds(200))
        studio.seek(to: 7)
        try await Task.sleep(for: .milliseconds(200))
        precondition(player.isPlaying && (7..<8).contains(player.currentTime))
        studio.preview(recording)
        studio.seek(to: 1)
        precondition(!player.isPlaying && abs(player.currentTime - 1) < 0.1)
        studio.loadPreview(nil)
        precondition(studio.player == nil)
        print("Seeking before playback, while playing and while paused passed")
        studio.plan = "First | Warm | 25"
        studio.generate()
        precondition(!studio.running && studio.status.contains("Check track"))
        studio.plan = "Intro | Warm | 95 | 1:48\nFinale | Fast | 155 | 3:10 | | es"
        studio.song.seed = 72
        studio.song.lyrics = "First verse\n---\nSecond verse"
        for album in ["Deep End", "Deep End (2)"] {
            studio.generate()
            for _ in 0..<150 where studio.running { try await Task.sleep(for: .milliseconds(100)) }
            precondition(!studio.running && studio.shelf == album && studio.tracks.count == 2)
            let data = try Data(contentsOf: studio.base.appendingPathComponent("album.json"))
            let jobs = try JSONDecoder().decode([Song].self, from: data)
            precondition(jobs.allSatisfy { $0.engine == .flash })
            precondition(jobs[0].language == nil && jobs[1].language == "es")
            precondition(jobs[1].seed == jobs[0].seed+1 && jobs[1].bpm == 155 && jobs[0].bpm == 95)
            precondition(jobs[0].duration == 108 && jobs[1].duration == 190)
            precondition(jobs[1].lyrics == "Second verse" && jobs[0].prompt.hasSuffix(" Warm"))
            studio.selection = Set(studio.tracks)
            precondition(studio.chosen.count == 2)
            let file = studio.tracks[0]
            precondition(studio.rating(for: file) == nil)
            studio.toggle(.good, for: file)
            let reopened = Studio(folder: root, renderer: script, preferences: prefs)
            precondition(reopened.rating(for: file) == .good)
            precondition(reopened.rating(for: studio.tracks[1]) == nil)
            studio.toggle(.bad, for: file)
            precondition(studio.rating(for: file) == .bad)
            studio.toggle(.bad, for: file)
            precondition(studio.rating(for: file) == nil && studio.chosen.count == 2)
            studio.toggle(.good, for: file)
        }
        print("Album queue, isolation, track settings, lyrics, validation and selection passed")
    }
}
