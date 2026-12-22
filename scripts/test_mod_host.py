"""Build trusted native samples and load them in disposable Windows test processes."""
import json
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "docs" / "examples"


def main():
    with tempfile.TemporaryDirectory(prefix="vodka-host-") as scratch:
        work = Path(scratch)
        env = dict(os.environ, LARP_DATA_DIR=str(work / "data"),
                   VODKA_TEST_HOST_EXAMPLES=scratch,
                   VODKA_TEST_ASSET_DLL=str(work / "legacy.dll"),
                   VODKA_TEST_LABEL_COUNT="1",
                   VODKA_TEST_TEXT_CASES=str(EXAMPLES / "text_provider.tsv"))

        def run(*args, cwd=ROOT):
            subprocess.run(args, cwd=cwd, env=env, check=True)

        run("cargo", "test", "--locked", "-p", "vodka-mod-api")
        run("cargo", "build", "--locked", "-p", "vodka-mod-api")
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version=1", "--no-deps"], cwd=ROOT)
        lib = Path(json.loads(metadata)["target_directory"]) / "debug" / "libvodka_mod_api.rlib"
        run("rustc", "--edition=2024", "--crate-type=cdylib", "--extern", f"vodka_mod_api={lib}",
            EXAMPLES / "host_plugin.rs", "-o", work / "rust_sample.dll")

        def build(source, name, cpp=False):
            run("cl", "/nologo", "/W4", "/WX", "/LD", "/std:c++17" if cpp else "/std:c17",
                "/TP" if cpp else "/TC", f"/I{EXAMPLES}", source, f"/Fe:{name}.dll", cwd=work)

        build(EXAMPLES / "host_plugin.c", "c_sample")
        build(EXAMPLES / "host_plugin.c", "cpp_sample", cpp=True)
        build(EXAMPLES / "text_provider.c", "legacy")
        combined = work / "combined.c"
        combined.write_text('#define VODKA_ENABLE_TEXT\n#include "host_plugin.c"\n'
                            '#include "text_provider.c"\n', encoding="ascii")
        for name in ("disabled", "enabled"):
            build(combined, name)

        for test in ("mods::host::tests::local_host_plugins", "mods::text::tests::local_text_provider"):
            result = subprocess.run(
                ["cargo", "test", "--locked", "-p", "larp", "--bin", "vodka",
                 "--", "--exact", test, "--ignored", "--nocapture"],
                cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True)
            print(result.stdout, end="")
            result.check_returncode()
            if "1 passed" not in result.stdout:
                raise RuntimeError(f"Expected to run {test}")


if __name__ == "__main__":
    main()
