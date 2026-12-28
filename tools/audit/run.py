"""Reproduce the headless audit against the local 0.6.16 fixtures. Run from a terminal."""
from pathlib import Path
import os
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
A = ROOT / "target/audit-0616"
QA = ROOT / "target/qa-0616"
REL = ROOT / "dist/0.6.16/windows-x64"


def path_of(name):
    return Path((REL / f"{name}-path.txt").read_text("utf-8-sig").strip()).resolve(strict=True)


def run(label, *cmd):
    print(label, flush=True)
    with (A / f"{label}.log").open("wb") as log:
        subprocess.run(cmd, check=True, stdout=log, stderr=log, cwd=A)


def script(label, name, *args):
    run(label, sys.executable, HERE / f"{name}.py", *args)


def probe(group, *args):
    os.environ["AUDIT_RUN"] = group
    (A / "traces" / group).mkdir(exist_ok=True)
    run(group, "cargo", "test", "--offline", "--release", "--locked", "--bin",
        "hazama-livemaker", "--", "--ignored", "--nocapture", *args)


if __name__ == "__main__":
    A.mkdir(parents=True, exist_ok=True)
    game = path_of("game")
    for key in list(os.environ):
        if key.startswith("HAZAMA_") or key == "AUDIT_RUN":
            del os.environ[key]
    os.environ.update(
        HAZAMA_GAME=str(game),
        HAZAMA_EXE=str(max(game.glob("*.exe"), key=lambda p: p.stat().st_size)),
        HAZAMA_QA_HD=str(path_of("hd-pak")),
        HAZAMA_SNAPSHOT=str((QA / "snapshot.dat").resolve(strict=True)),
        HAZAMA_QA_VIDEO="1",
        HAZAMA_PAGES="10018",
        PATH=str(path_of("ffmpeg").parent) + os.pathsep + os.environ["PATH"],
    )
    script("prepare", "prepare")
    for p in (ROOT / "target/game-data").glob("*.lsb"):
        shutil.copyfile(p, A / "target/game-data" / p.name)
    for name in ("scan", "assets", "records"):
        run(name, "cargo", "run", "--release", "--offline", "--locked", "--example", name)
    probe("survey", "survey_scenarios")
    probe("live", "windows::playback_test::live_", "--skip", "live_timeline_frames",
          "--skip", "live_saved_slots", "--test-threads=2")
    backup = (QA / "port-backup").resolve(strict=True)
    os.environ.update(HAZAMA_QA_SLOTS=str(backup), HAZAMA_SNAPSHOT=str(backup / "status.dat"))
    probe("slots", "live_saved_slots", "live_preview_once", "live_chapter_manual",
          "--test-threads=1")
    os.environ["HAZAMA_SNAPSHOT"] = str(QA / "snapshot.dat")
    del os.environ["HAZAMA_QA_SLOTS"]
    for group in ("extra", "blocks", "edges", "choices"):
        script("jobs-" + group, "jobs", group)
        probe(group, "extended_audit")
    script("explore", "choices")
    script("report", "report")
    script("timeline", "check_timeline")
    print("Audit complete")

