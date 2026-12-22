"""Build and verify the three NVForever components as one MO2 archive."""

from mojave import SLOT
import json
import os
import subprocess
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MODULES = (".", "fragments/patrols", "fragments/raiders")


def run(*args):
    return subprocess.run(
        ["fnvtool", "codemod", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE
    ).stdout


def main():
    version = tomllib.loads((ROOT / "codemod.toml").read_text())["version"]
    suffix = "-local" if "ALIFE_ROADS" in os.environ else ""
    output = ROOT.parent / f"ALife-FNV-{version}{suffix}.zip"
    for module in MODULES:
        run("build", module)
        run("check", module)
    graph = json.loads(run("check-graph", *MODULES))
    ids = ["alife-fnv", "alife-patrols", "alife-raiders"]
    if not graph["ok"] or graph["disabled"] or graph["load_order"] != ids:
        raise RuntimeError(graph)

    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        combined = Path(tmp) / output.name
        with zipfile.ZipFile(combined, "w") as bundle:
            for module, name in zip(MODULES, ids):
                part = Path(tmp) / f"{name}.zip"
                run("package", module, "--out", str(part))
                with zipfile.ZipFile(part) as package:
                    base = f"NVForever/CodeMods/{name}/"
                    entries = ["codemod.toml", "mod.wasm"] + (["config.toml"] if name == "alife-fnv" else [])
                    if sorted(package.namelist()) != sorted(base + e for e in entries):
                        raise RuntimeError(package.namelist())
                    for entry in entries:
                        data = package.read(base + entry)
                        if (
                            name == "alife-fnv"
                            and entry == "mod.wasm"
                            and not suffix
                            and data.count(SLOT) != 1
                        ):
                            raise RuntimeError("Missing or ambiguous road data slot")
                        if data != (ROOT / module / entry).read_bytes():
                            raise RuntimeError(f"Package mismatch in {name}/{entry}")
                        bundle.writestr(
                            package.getinfo(base + entry),
                            data,
                            compress_type=zipfile.ZIP_DEFLATED,
                        )
        with zipfile.ZipFile(combined) as check:
            if check.testzip() is not None or len(check.namelist()) != 7:
                raise RuntimeError("Archive verification failed")
        combined.replace(output)
    print(output)


if __name__ == "__main__":
    main()
