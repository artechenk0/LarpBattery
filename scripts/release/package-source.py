"""Reproducible, allowlisted source kit for a native PowerShell build without Node."""

from hashlib import sha256
from os import name as os_name
from pathlib import Path
from subprocess import check_call, check_output
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[2]
PATTERNS = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "Build.cmd",
    "crates/*/Cargo.toml", "crates/*/build.rs", "crates/*/src/**/*.rs", "crates/*/examples/*.rs",
    "crates/batteryshow-windows/tauri.conf.json",
    "crates/batteryshow-windows/icons/icon.ico", "crates/batteryshow-windows/icons/tray.png",
    "frontend/package.json", "frontend/package-lock.json", "frontend/tsconfig.json",
    "frontend/vite.config.ts", "frontend/playwright.config.ts", "frontend/index.html",
    "frontend/src/**/*.ts", "frontend/src/**/*.tsx", "frontend/src/**/*.css", "frontend/tests/*.ts",
    "frontend/dist/index.html", "frontend/dist/assets/*.js", "frontend/dist/assets/*.css",
    "scripts/build.ps1", "scripts/release/verify-exe.ps1",
    "scripts/diagnostics/measure.ps1", "scripts/diagnostics/G435-smart.cmd",
    "scripts/diagnostics/snapshot.ps1",
    "docs/development/build.md",
)


def main():
    revision = check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    # Always rebuild before exporting. A checksum of a stale dist is not enough.
    npm = "npm.cmd" if os_name == "nt" else "npm"
    check_call([npm, "run", "build"], cwd=ROOT / "frontend")
    files = {}
    for pattern in PATTERNS:
        paths = list(ROOT.glob(pattern))
        if not paths:
            raise FileNotFoundError(pattern)
        for path in paths:
            if path.is_symlink() or not path.resolve().is_relative_to(ROOT):
                raise ValueError(f"Unexpected source path: {path}")
            files[path.relative_to(ROOT).as_posix()] = path.read_bytes()

    digest = sha256()
    for name, data in sorted(files.items()):
        digest.update(name.encode() + b"\0" + sha256(data).digest())
    source_id = digest.hexdigest()
    files["SOURCE_ID.txt"] = f"Base commit: {revision}\nSource SHA256: {source_id}\n".encode()
    output = ROOT / "target" / "transfer" / f"BatteryShow-source-{source_id[:12]}.zip"
    output.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(output, "w") as archive:
        for name, data in sorted(files.items()):
            archive.writestr(ZipInfo(name), data, compress_type=ZIP_DEFLATED)
    print(output)


if __name__ == "__main__":
    main()
