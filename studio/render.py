"""Generate one local Studio take. Never process the returned audio."""
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import socket
import subprocess
import sys
import tempfile
import time

MODEL = "acestep-v15-xl-turbo"
LM = "acestep-5Hz-lm-1.7B"


def track_name(job):
    title = "".join(c for c in job["title"] if c.isalnum() or c in " -_").strip()[:60] or "Track"
    return f"{title} - {int(job['seed'])}"


def render_step(job, destination):
    root = Path.cwd()
    sys.path.insert(0, str(root))
    for model in [MODEL, LM, "vae", "Qwen3-Embedding-0.6B"]:
        if not (root / "checkpoints" / model).is_dir():
            raise RuntimeError(f"Missing ACE-Step checkpoint: {model}")
    from acestep.handler import AceStepHandler
    from acestep.llm_inference import LLMHandler
    from acestep.inference import GenerationParams, GenerationConfig, generate_music

    print("Loading XL Turbo", flush=True)
    dit = AceStepHandler()
    message, ok = dit.initialize_service(project_root=str(root), config_path=MODEL,
                                         device="auto", offload_to_cpu=False)
    if not ok:
        raise RuntimeError(message)
    lm = LLMHandler()
    backend = "mlx" if platform.machine() == "arm64" else "pt"
    print("Loading the 1.7B language model", flush=True)
    message, ok = lm.initialize(checkpoint_dir=str(root / "checkpoints"), lm_model_path=LM,
                                backend=backend, device="auto", offload_to_cpu=False, dtype=None)
    if not ok:
        raise RuntimeError(message)
    seed = job["seed"]
    lyrics = job.get("lyrics", "").strip()
    params = GenerationParams(task_type="text2music", thinking=True, caption=job["prompt"],
                              use_cot_caption=False, use_cot_language=False,
                              lyrics=lyrics or "[Instrumental]", instrumental=not lyrics,
                              bpm=job["bpm"], keyscale=job["key"], timesignature="4",
                              vocal_language=job.get("language", "en") if lyrics else "unknown",
                              duration=job["duration"], inference_steps=8, guidance_scale=1.0, seed=seed)
    config = GenerationConfig(batch_size=1, use_random_seed=False, seeds=[seed],
                              audio_format="mp3", mp3_bitrate="320k")
    destination.mkdir(parents=True, exist_ok=True)
    commit = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    with tempfile.TemporaryDirectory(dir=destination) as work:
        print("Composing and rendering", flush=True)
        result = generate_music(dit, lm, params=params, config=config, save_dir=work)
        if not result.success or not result.audios:
            raise RuntimeError(f"{result.status_message} {result.error}")
        src = Path(result.audios[0]["path"])
        if src.suffix.lower() != ".mp3" or not src.stat().st_size:
            raise RuntimeError("MP3 export failed. Check ffmpeg.")
        save(src, destination, dict(job, engine="step", model=MODEL, lm=LM, backend=backend,
                                   acestep_commit=commit, steps=8, mp3_bitrate="320k",
                                   use_cot_caption=False, use_cot_language=False, guidance=1.0,
                                   thinking=True, time_signature="4"))


def save(src, destination, metadata):
    name = track_name(metadata)
    index = 1
    target = destination / (name + ".mp3")
    while target.exists() or target.with_suffix(".json").exists():
        index += 1
        target = destination / f"{name} ({index}).mp3"
    metadata.update(file=target.name, sha256=hashlib.sha256(src.read_bytes()).hexdigest())
    with target.with_suffix(".json").open("x") as settings:
        json.dump(metadata, settings, indent=2)
    os.replace(src, target)
    print(target, flush=True)


def flash_args(job, work):
    lyrics = job.get("lyrics", "").strip()
    prompt = " ".join(job["prompt"].split())
    plan = work / "song.plan.yaml"
    fields = {"bpm": int(job["bpm"]), "keyscale": job["key"], "timesignature": 4,
              "duration": int(job["duration"])}
    args = ["run", "--json", "--plan", plan, "--seed", str(job["seed"]),
            "--hissyfilter", "0", "-o", work / "song.mp3"]
    if lyrics:
        fields["language"] = job.get("language") or "en"
        words = work / "lyrics.txt"
        words.write_text(lyrics, encoding="utf-8")
        args.extend(["--lyrics-file", words])
    else:
        prompt = "Instrumental. " + prompt
    # Keep the user's arrangement intact through both planning and synthesis.
    fields["caption"] = prompt
    plan.write_text("".join(f"{k}: {v}\n" for k, v in fields.items()), encoding="utf-8")
    return args + ["--", prompt]


def shutdown(child):
    if child.poll() is None:
        child.send_signal(signal.SIGINT)
        try:
            child.wait(timeout=15)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def run_flash(cli, job, work):
    # Own a per-take local service. Never reuse a different model, a paid API
    # service or another user's session. Release GPU memory on stop and exit.
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = str(sock.getsockname()[1])
    env = dict(os.environ, ACEMUSIC_HOST=f"http://127.0.0.1:{port}")
    env.pop("ACE_API_KEY", None)
    command = [cli, "serve", "--port", port, "--out", work / "library",
               "--model", "flash", "--backend", "mlx", "--lm-backend", "mlx", "--staged"]
    service = subprocess.Popen(command, env=env)
    try:
        deadline = time.monotonic() + 300
        while service.poll() is None and time.monotonic() < deadline:
            status = json.loads(subprocess.check_output([cli, "ps", "--json"], env=env, timeout=10))
            if status["running"]:
                if status.get("billed") or status.get("online"):
                    raise RuntimeError("Refusing a remote model")
                break
            time.sleep(0.5)
        else:
            raise RuntimeError("Local Flash service did not start")
        client = subprocess.Popen([cli, *flash_args(job, work)], env=env, stdout=subprocess.PIPE)
        try:
            output, _ = client.communicate()
            if client.returncode:
                raise RuntimeError("ACE Music generation failed")
            return json.loads(output)
        finally:
            shutdown(client)
    finally:
        shutdown(service)


def render_flash(job, destination):
    cli = Path.home() / ".local/bin/acemusic"
    if not cli.is_file():
        raise RuntimeError(f"Install the ACE Music CLI at {cli} and run setup and download first.")
    version = subprocess.check_output([cli, "--version"], text=True).strip()
    print(f"Loading ACE Music V1 Flash · {version}", flush=True)
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination, prefix=".flash-") as tmp:
        work = Path(tmp)
        result = run_flash(cli, job, work)
        src = work / "song.mp3"
        if not src.stat().st_size or result["format"] != "mp3" or result["seconds"] <= 0:
            raise RuntimeError("Flash returned no complete MP3")
        save(src, destination, dict(job, engine="flash", model="ACE-Music-V1-Flash",
                                   backend="mlx", cli=version, time_signature="4",
                                   flash_plan=result["plan"], actual_duration=result["seconds"]))


def render(job, destination):
    engine = job.get("engine", "step")  # Existing album plans predate Flash.
    if engine == "flash":
        render_flash(job, destination)
    elif engine == "step":
        render_step(job, destination)
    else:
        raise ValueError(f"Unknown engine: {engine}")


def stop_render(*_):
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    raise SystemExit(130)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, stop_render)
    render(json.loads(Path(sys.argv[1]).read_text()), Path(sys.argv[2]).resolve())
