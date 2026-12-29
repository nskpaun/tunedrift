"""One local ACE-Step job per process, following RoseOS-1 PR 906."""
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile

MODEL = "acestep-v15-xl-turbo"
LM = "acestep-5Hz-lm-1.7B"


def track_name(job):
    title = "".join(c for c in job["title"] if c.isalnum() or c in " -_").strip()[:60] or "Track"
    return f"{title} - {int(job['seed'])}"


def render(job, destination):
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
        name = track_name(job)
        index = 1
        target = destination / (name + ".mp3")
        while target.exists() or target.with_suffix(".json").exists():
            index += 1
            target = destination / f"{name} ({index}).mp3"
        metadata = dict(job, model=MODEL, lm=LM, backend=backend, acestep_commit=commit,
                        steps=8, mp3_bitrate="320k", use_cot_caption=False, use_cot_language=False,
                        guidance=1.0, thinking=True, time_signature="4", file=target.name,
                        sha256=hashlib.sha256(src.read_bytes()).hexdigest())
        target.with_suffix(".json").write_text(json.dumps(metadata, indent=2))
        os.replace(src, target)
        print(target, flush=True)


if __name__ == "__main__":
    render(json.loads(Path(sys.argv[1]).read_text()), Path(sys.argv[2]))
