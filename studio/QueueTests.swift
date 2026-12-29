import Foundation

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
        out = pathlib.Path(sys.argv[2])
        n = int(job['title'][:2])
        assert len(list(out.glob('*.mp3'))) == n-1
        (out / (job['title']+' - '+str(job['seed'])+'.mp3')).touch()
        """.write(to: script, atomically: true, encoding: .utf8)
        let studio = Studio(folder: root, renderer: script)
        studio.plan = "First | Warm | 25"
        studio.generate()
        precondition(!studio.running && studio.status.contains("Check track"))
        studio.plan = "Intro | Warm | 95\nFinale | Fast | 155"
        studio.song.seed = 72
        studio.song.lyrics = "First verse\n---\nSecond verse"
        for album in ["Deep End", "Deep End (2)"] {
            studio.generate()
            for _ in 0..<150 where studio.running { try await Task.sleep(for: .milliseconds(100)) }
            precondition(!studio.running && studio.shelf == album && studio.tracks.count == 2)
            let data = try Data(contentsOf: studio.base.appendingPathComponent("album.json"))
            let jobs = try JSONDecoder().decode([Song].self, from: data)
            precondition(jobs[1].seed == jobs[0].seed+1 && jobs[1].bpm == 155 && jobs[0].bpm == 95)
            precondition(jobs[1].lyrics == "Second verse" && jobs[0].prompt.hasSuffix(" Warm"))
            studio.selection = Set(studio.tracks)
            precondition(studio.chosen.count == 2)
        }
        print("Album queue, isolation, track settings, lyrics, validation and selection passed")
    }
}
