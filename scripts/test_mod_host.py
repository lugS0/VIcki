"""Build trusted native samples and load them in disposable Windows test processes."""
import json
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "docs" / "examples"


def main():
    with tempfile.TemporaryDirectory(prefix="vicki-host-") as scratch:
        work = Path(scratch)
        env = dict(os.environ, LARP_DATA_DIR=str(work / "data"),
                   VICKI_TEST_HOST_EXAMPLES=scratch,
                   VICKI_TEST_ASSET_DLL=str(work / "legacy.dll"),
                   VICKI_TEST_LABEL_COUNT="1",
                   VICKI_TEST_TEXT_CASES=str(EXAMPLES / "text_provider.tsv"))

        def run(*args, cwd=ROOT):
            subprocess.run(args, cwd=cwd, env=env, check=True)

        run("cargo", "test", "--locked", "-p", "vicki-mod-api")
        run("cargo", "build", "--locked", "-p", "vicki-mod-api")
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version=1", "--no-deps"], cwd=ROOT)
        lib = Path(json.loads(metadata)["target_directory"]) / "debug" / "libvicki_mod_api.rlib"
        for source, name in (("host_plugin.rs", "rust_sample"), ("tick_plugin.rs", "rust_tick")):
            run("rustc", "--edition=2024", "--crate-type=cdylib", "-Dwarnings", "--extern",
                f"vicki_mod_api={lib}", EXAMPLES / source, "-o", work / f"{name}.dll")

        def build(source, name, cpp=False):
            run("cl", "/nologo", "/W4", "/WX", "/LD", "/std:c++17" if cpp else "/std:c17",
                "/TP" if cpp else "/TC", f"/I{EXAMPLES}", source, f"/Fe:{name}.dll", cwd=work)

        build(EXAMPLES / "host_plugin.c", "c_sample")
        build(EXAMPLES / "host_plugin.c", "cpp_sample", cpp=True)
        build(EXAMPLES / "tick_plugin.c", "c_tick")
        build(EXAMPLES / "tick_plugin.c", "cpp_tick", cpp=True)
        build(EXAMPLES / "save_events.c", "c_saves")
        build(EXAMPLES / "save_events.c", "cpp_saves", cpp=True)
        build(EXAMPLES / "text_provider.c", "legacy")
        combined = work / "combined.c"
        combined.write_text('#define VICKI_ENABLE_TEXT\n#include "host_plugin.c"\n'
                            '#include "text_provider.c"\n', encoding="ascii")
        for name in ("disabled", "enabled"):
            build(combined, name)

        saves = "mods::host::game_events::tests::local_save_plugins"
        for test, gate in (
            ("mods::host::tests::local_host_plugins", "0"),
            ("mods::text::tests::local_text_provider", "0"),
            ("mods::host::game_events::tests::local_tick_plugins", "0"),
            ("mods::host::game_events::tests::local_tick_plugins", "1"),
            ("mods::host::game_events::tests::local_tick_unavailable", "0"),
            (saves, "0"),
            (saves, "1"),
        ):
            result = subprocess.run(
                ["cargo", "test", "--locked", "-p", "larp", "--bin", "vicki",
                 "--", "--exact", test, "--ignored", "--nocapture"],
                cwd=ROOT, env=dict(env, VICKI_EXPERIMENTAL_SAVE_EVENTS=gate),
                stdout=subprocess.PIPE, text=True)
            print(result.stdout, end="")
            result.check_returncode()
            if "1 passed" not in result.stdout:
                raise RuntimeError(f"Expected to run {test}")


if __name__ == "__main__":
    main()
