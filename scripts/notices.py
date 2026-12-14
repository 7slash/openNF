#!/usr/bin/env python3
"""Collect the locked target's Cargo notices as UTF-8 text on stdout."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
from xml.etree import ElementTree


ROOT = Path(__file__).resolve().parents[1]
NOTICES = ROOT / "packaging" / "notices"
LICENSE = re.compile(r"^(?:UN)?LICEN[SC]E|^COPYING", re.I)
NOTICE = re.compile(r"^(?:COPYRIGHT|NOTICE|THIRD[_-]PARTY[_-]NOTICE|ATTRIBUTION)", re.I)
# Each revision comes from .cargo_vcs_info.json. Identical upstream files
# across revisions are kept only once. Never substitute a moving branch.
UPSTREAM = {
    "https://github.com/madsmtm/objc2": [
        ("LICENSE.txt", "objc2-MIT.txt", {
            "4fc083f1c6d6784577e38b0ee8dbd344481e2fd2",
            "5237cbf081d04ef75a1f6a207b4018e7c1ae7438",
            "e282618be4c3a3b9542957e0c8540e9588472ce8",
        }),
        ("LICENSE.md", "objc2-LICENSE.md", {
            "b4167b582b2f75f9a1be75495c41b765344fd03c",
            "d7d2fa23ceaa5e6096c923b081040e5d81b3b9df",
            "8d214f5477365ffcbcbb7de058c86ed9a518efb7",
            "7b1abfd750a2cacaea71d6a56ecfb83cb7de560b",
        }),
    ],
    "https://github.com/DioxusLabs/taffy": [
        ("LICENSE", "taffy-MIT.txt", {"d0ab9cf7344d702d2d24774d31e5237bde989c14"}),
    ],
    "https://github.com/harfbuzz/harfrust": [
        ("LICENSE", "harfrust-MIT.txt", {"efdae3142ab76a2f1524d72cff9e3dfdc5afd7ca"}),
    ],
    "https://github.com/Riey/xim-rs": [
        ("LICENSE", "xim-rs-MIT.txt", {"79288e8e39c58620da46eb2be632b304e81b05bb"}),
    ],
}
# Additional texts outside the package root in the versions in Cargo.lock.
NESTED = {
    "regex-syntax": ["src/unicode_tables/LICENSE-UNICODE"],
    "tracing-core": ["src/spin/LICENSE"],
    "wayland-client": ["wayland.xml"],
    "wayland-protocols": ["protocols/COPYING", "protocols/**/*.xml"],
    "wayland-protocols-plasma": ["plasma-wayland-protocols/LICENSES/*.txt",
                                  "plasma-wayland-protocols/src/protocols/*.xml"],
    "wayland-protocols-wlr": ["wlr-protocols/**/*.xml"],
    "freetype-sys": ["freetype2/LICENSE.TXT", "freetype2/docs/FTL.TXT", "freetype2/docs/GPLv2.TXT"],
}
# GPUI's file headers cite these revisions separately from its Apache license.
TERMINAL = ("terminal-MIT.txt",
            "https://github.com/microsoft/terminal/blob/1283c0f5b99a2961673249fa77c6b986efb5086c/LICENSE")
SLUG = ("slug-MIT.txt",
        "https://github.com/EricLengyel/Slug/blob/be3c13eb7d63f9e8aa5c583e42d92c374cb91d98/LICENSE-MIT")
ISAHC = ("isahc-MIT.txt",
         "https://github.com/sagebind/isahc/blob/5c533f1ef4d6bdf1fd291b5103c22110f41d0bf0/LICENSE")
GPUI_NOTICES = {
    "gpui": [TERMINAL],
    "gpui_http_client": [ISAHC],
    "gpui_platform_apple": [SLUG],
    "gpui_platform_linux": [("gpui-x11.txt", "X11 backend credits")],
    "gpui_renderer_wgpu": [SLUG, TERMINAL],
    "gpui_renderer_d3d11": [SLUG, TERMINAL],
}


def packages(target):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target
    ], cwd=ROOT))
    graph = metadata["resolve"]
    nodes = {node["id"]: node for node in graph["nodes"]}
    queue = [graph["root"]]
    seen = set()
    while queue:
        key = queue.pop()
        if key in seen:
            continue
        seen.add(key)
        for edge in nodes[key]["deps"]:
            if any(d["kind"] != "dev" for d in edge["dep_kinds"]):
                queue.append(edge["pkg"])
    seen.remove(graph["root"])
    return sorted((p for p in metadata["packages"] if p["id"] in seen),
                  key=lambda p: (p["name"], p["version"]))


def collect(package, extra):
    root = Path(package["manifest_path"]).resolve().parent
    paths = {f for f in root.iterdir() if LICENSE.match(f.name) or NOTICE.match(f.name)}
    declared = package["license_file"]
    if declared:
        paths.add(root / declared)
    for pattern in NESTED.get(package["name"], []):
        paths.update(root.glob(pattern))

    found = False
    files = {}
    for path in sorted(paths):
        if not path.is_file() or path.is_symlink() or root not in path.resolve().parents:
            continue
        if path.suffix == ".xml":
            # Bindings are generated from protocols with their own notices.
            body = ElementTree.parse(path).findtext("copyright", "").strip()
        else:
            body = path.read_text(encoding="utf-8")
        if not body.strip():
            continue
        files[path.relative_to(root).as_posix()] = body
        if path == root / (declared or "") or (path.parent == root and LICENSE.match(path.name)):
            found = True
    if extra and extra.is_file():
        body = extra.read_text(encoding="utf-8")
        if body.strip():
            files[extra.name] = body
            found = True
    return files, found


def embedded_notices(package, files):
    name = package["name"]
    if name == "gpui_platform_macos":
        return "NOTICE" in files and "LICENSE-APACHE" in files
    if name not in GPUI_NOTICES:
        return True
    if upstream_revision(package) != "531fd5df2f7fb9c6f8406f885c5254dfa5755ba9":
        return False
    for filename, source in GPUI_NOTICES[name]:
        body = (NOTICES / filename).read_text(encoding="utf-8")
        if not body.strip():
            return False
        files[source] = body
    return True


def upstream_revision(package):
    vcs = Path(package["manifest_path"]).with_name(".cargo_vcs_info.json")
    if vcs.is_file():
        return json.loads(vcs.read_text(encoding="utf-8")).get("git", {}).get("sha1")
    return None


def supplement(package, files, standard):
    source = package["repository"]
    revision = upstream_revision(package)
    license_id = package["license"] or ""
    for path, filename, revisions in UPSTREAM.get(source, []):
        if revision in revisions and license_id == "MIT":
            files[f"{source}/blob/{revision}/{path}"] = (NOTICES / filename).read_text(encoding="utf-8")
            if filename == "objc2-LICENSE.md":
                # Recent releases link to the MIT terms. Retain the earlier
                # project's copyright notice alongside that declaration.
                previous = "5237cbf081d04ef75a1f6a207b4018e7c1ae7438"
                files[f"Earlier MIT notice  {source}/blob/{previous}/LICENSE.txt"] = (
                    NOTICES / "objc2-MIT.txt"
                ).read_text(encoding="utf-8")
            return True
    # Only select Apache from simple alternatives. Combined licenses with
    # additional obligations must be reviewed explicitly.
    if not standard:
        return False
    if "Apache-2.0" in re.split(r" OR |/", license_id) and " AND " not in license_id:
        files["Apache-2.0 terms from anyhow 1.0.105 / LICENSE-APACHE"] = standard["APACHE"]
        return True
    # The direct child of the SeaHash release added only the missing LICENSE.
    # Reuse the local text only when it matches that upstream file byte for byte.
    if (source == "https://gitlab.redox-os.org/redox-os/seahash"
            and package["name"] == "seahash" and license_id == "MIT"
            and revision == "94b632aeac099031c373599313d5b5f0acbbaec0"
            and hashlib.sha256(standard["MIT"].encode("utf-8")).hexdigest()
            == "23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3"):
        fix = "3088c5c912b70b586d27bf553fbe964e025a2c89"
        files[f"{source}/-/blob/{fix}/LICENSE"] = standard["MIT"]
        return True
    return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="Rust target triple (default is the host)")
    parser.add_argument("--extra", type=Path, help="Directory of reviewed <crate>-<version>.txt files")
    parser.add_argument("--strict", action="store_true", help="Exit with status 1 for missing license files")
    args = parser.parse_args()
    target = args.target or subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
    crates = packages(target)
    # Use only this reviewed version, whose texts have no author-specific additions.
    anyhow = next((p for p in crates if p["name"] == "anyhow" and p["version"] == "1.0.105"), None)
    standard = {
        kind: Path(anyhow["manifest_path"]).with_name("LICENSE-" + kind).read_text(encoding="utf-8")
        for kind in ("APACHE", "MIT")
    } if anyhow else {}
    output = ["openNF third-party notices", target, "Default features, including build dependencies."]
    missing = []
    texts = {}
    for package in crates:
        name, version = package["name"], package["version"]
        label = f"{name}-{version}"
        files, found = collect(package, args.extra and args.extra / (label + ".txt"))
        if not found:
            found = supplement(package, files, standard)
        output.extend(["", label, package["license"] or package["license_file"] or "Undeclared license"])
        if package["source"] == "registry+https://github.com/rust-lang/crates.io-index":
            output.append(f"Source archive  https://static.crates.io/crates/{name}/{label}.crate")
        if package["repository"]:
            output.append(package["repository"])
        embedded = embedded_notices(package, files)
        if not found or not embedded:
            output.append("REVIEW  Missing package license text" if not found
                          else "REVIEW  Check embedded GPUI notices against this revision")
            if commit := upstream_revision(package):
                output.append(f"Upstream revision  {commit}")
            missing.append(label)
        for filename, body in files.items():
            number = texts.setdefault(body, len(texts) + 1)
            output.append(f"  [{number}] {filename}")

    for body, number in texts.items():
        output.extend(["", f"----- [{number}] -----", body])
    sys.stdout.buffer.write(("\n".join(output) + "\n").encode("utf-8"))
    print(f"{target} - {len(crates)} packages, {len(texts)} distinct texts, {len(missing)} missing.",
          file=sys.stderr)
    if missing:
        print("Review missing files for " + ", ".join(missing), file=sys.stderr)
    return 1 if args.strict and missing else 0


if __name__ == "__main__":
    sys.exit(main())
