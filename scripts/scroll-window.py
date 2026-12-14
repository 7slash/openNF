"""Measure physical grid motion and actual Metal presentation in a native window."""
import csv
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
# The harness changes only the temporary copy. Capture the *rendered* position
# of each thumbnail using its atlas tile coordinates, never paths or image data.
PROBE = r"""
        unsafe extern "C" { fn CACurrentMediaTime() -> f64; }
        let submit = unsafe { CACurrentMediaTime() };
        let mut tiles = String::new();
        for sprite in &scene.polychrome_sprites {
            use std::fmt::Write;
            let b = sprite.bounds;
            if b.size.height.0 > 70. && b.size.width.0 > 70. {
                let tile = sprite.tile;
                let _ = write!(tiles, " {}.{}.{}:{:.2}", tile.texture_id.index,
                    tile.bounds.origin.x.0, tile.bounds.origin.y.0, b.origin.y.0);
            }
        }
        eprintln!("DRAW {submit:.9}{tiles}");
        let callback = RcBlock::new(move |d: ptr::NonNull<ProtocolObject<dyn MTLDrawable>>| {
            // Metal owns the drawable for the duration of this handler.
            let d = unsafe { d.as_ref() };
            eprintln!("DISPLAY {submit:.9} {:.9}", d.presentedTime());
        });
        // The handler captures only a timestamp. Metal copies it on registration.
        unsafe { drawable.addPresentedHandler(RcBlock::as_ptr(&callback)); }
"""


def replace(path, key, value):
    text = path.read_text()
    if text.count(key) != 1:
        raise RuntimeError(f"Update the timing probe for {path.name}")
    path.write_text(text.replace(key, value))


def build(work):
    host = subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--offline",
         "--filter-platform", host], cwd=ROOT))
    gpu = next(Path(p["manifest_path"]).parent for p in metadata["packages"]
               if p["name"] == "gpui_platform_apple")
    for name in ["Cargo.toml", "Cargo.lock", "build.rs"]:
        shutil.copy(ROOT / name, work)
    for name in ["vendor", "src", "assets"]:
        shutil.copytree(ROOT / name, work / name)
    shutil.copytree(gpu, work / "apple")
    renderer = work / "apple/src/metal_renderer.rs"
    key = "        if self.presents_with_transaction {\n            command_buffer.commit();"
    replace(renderer, key, PROBE + key)
    with (work / "Cargo.toml").open("a") as manifest:
        manifest.write('\n[patch.crates-io.gpui_platform_apple]\npath = "apple"\n'
                       '\n[[bin]]\nname = "scroll-probe"\npath = "src/main.rs"\n')
    main = work / "src/main.rs"
    main.write_text(main.read_text().split("fn main() ->")[0] +
                    (ROOT / "scripts/scroll-window.rs").read_text())
    replace(work / "src/app.rs", "        app.reload(None, cx);",
            "        app.mode = Mode::Grid;\n        app.loc.scope = Scope::Kind(Kind::Image);\n"
            "        app.reload(None, cx);")
    replace(work / "src/app/navigation.rs", "    pub(super) fn viewport(&self)",
            "    pub(crate) fn viewport(&self)")
    key = "        self.motion.set_enabled("
    replace(work / "src/app/chrome.rs", key,
            '        eprintln!("GRID {} {} {}", -f32::from(self.viewport().offset().y), '
            'self.results.len(), self.columns);\n' + key)
    target = Path(metadata["target_directory"])
    subprocess.run(["cargo", "build", "--offline", "--release", "--bin", "scroll-probe",
                    "--target-dir", str(target)], cwd=work, check=True)
    shutil.copy(target / os.getenv("CARGO_BUILD_TARGET", "") / "release/scroll-probe", work)


def report(log, dest):
    frames, shown = {}, {}
    sample = None
    for line in log.splitlines():
        parts = line.split()
        if not parts:
            continue
        key, *values = parts
        if key == "WINDOW":
            period, scale = float(values[0])/1e6, float(values[1])
            if values[2] != "true":
                raise RuntimeError("Test window did not become active")
            print(line)
        elif key == "GRID":
            offset, count, columns = values
        elif key == "INPUT":
            sample = values
        elif key == "DRAW" and sample:
            tiles = {k: float(y) for k, y in (v.split(":") for v in values[1:])}
            frames[values[0]] = (sample, float(offset), tiles)
        elif key == "DISPLAY":
            shown[values[0]] = float(values[1])
    if not frames or float(offset) != float(sample[2]):
        raise RuntimeError("Scroll did not reach the requested destination")
    previous = None
    rows = []
    for submit, (event, position, tiles) in frames.items():
        presentation = shown.get(submit, 0)
        row = [*event, submit, f"{presentation:.9f}", position]
        if previous:
            last, old_y, old_tiles = previous
            common = tiles.keys() & old_tiles.keys()
            if not common:
                raise RuntimeError("No shared thumbnails to measure")
            step = statistics.median(old_tiles[k] - tiles[k] for k in common)
            interval = round((presentation - last)*1000, 5) if presentation and last else 0
            row.extend([interval, step, len(common), len(tiles.keys() - old_tiles.keys()),
                        round((position - old_y)*scale, 4)])
        else:
            row.extend([""]*5)
        row.extend([period, scale, count, columns])
        rows.append(row)
        previous = presentation, position, tiles
    with dest.open("x", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["input_s", "delivery_s", "requested_pt", "submit_s", "presented_s",
                         "offset_pt", "gap_ms", "thumbnail_step_px", "matched", "new_tiles",
                         "offset_step_px", "period_ms", "scale", "items", "columns"])
        writer.writerows(rows)
    moving = rows[1:]
    changes = [(float(b[0]), abs(b[7] - a[7])) for a, b in zip(moving, moving[1:])]
    # Compare adjacent movements, even when both are nonzero. The deceleration
    # command starts at 1 s. Report changes separately from timing gaps.
    lift = max(step for t, step in changes if 0.95 <= t <= 1.10)
    braking = max(step for t, step in changes if t >= 1.)
    drops = sum(float(r[4]) == 0 for r in rows)
    late = sum(r[6] > 1.5*period for r in moving)
    invalid = sum(r[6] <= 0 or abs(r[7] - r[10]) > 1.1 for r in moving)
    still = sum(r[7] == 0 and abs(r[10]) >= 1 for r in moving)
    print(f"{dest.name}   {len(rows)} submitted, {drops} dropped or unconfirmed, "
          f"{late} long intervals, {still} stationary despite ≥1 px movement")
    print(f"Largest change in travel per frame at lift {lift:g} px, during braking {braking:g} px")
    if invalid:
        print(f"{invalid} intervals had missing timing or inconsistent tile movement")
    return drops == late == still == invalid == 0


if __name__ == "__main__":
    if not os.environ.get("OPENNF_DATA_DIR"):
        sys.exit("Run scripts/scroll-bench.sh --window OUTPUT.csv to create a test library")
    source = os.environ.get("OPENNF_SCROLL_SOURCE", "120")
    if source not in ("60", "120"):
        sys.exit("OPENNF_SCROLL_SOURCE must be 60 or 120")
    work, dest = map(Path, sys.argv[1:])
    work.mkdir()
    build(work)
    result = subprocess.run([work / "scroll-probe"], env=dict(os.environ, PROBE_SOURCE=source),
                            check=True, stderr=subprocess.PIPE, text=True, timeout=30)
    sys.exit(0 if report(result.stderr, dest) else 1)
