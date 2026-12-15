#!/usr/bin/env python3
"""slim-image.py IN.tar OUT.tar TAG PATH...: a docker-save image with one more layer that deletes
PATH... (whiteout files, as `RUN rm -rf PATH...` in a Dockerfile would), tagged TAG.

The Zulip image carries its build's tools: uv's download cache, the Go toolchain's sources,
GCC and the C headers. Without them the image's tree is about 800 MiB smaller, and the guest's
disk, which hvx limits to 4 GiB, holds Zulip with PostgreSQL, RabbitMQ and Redis. The server
does not run any of them.
"""
import hashlib
import io
import json
import sys
import tarfile


def main() -> None:
    src, out, tag, paths = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
    inp = tarfile.open(src)
    manifest = json.load(inp.extractfile("manifest.json"))
    m = manifest[0]
    config = json.load(inp.extractfile(m["Config"]))

    # the new layer: one whiteout file per path
    lb = io.BytesIO()
    with tarfile.open(fileobj=lb, mode="w", format=tarfile.PAX_FORMAT) as lt:
        dirs = set()
        for p in sorted(paths):
            p = p.strip("/")
            d, b = p.rsplit("/", 1) if "/" in p else ("", p)
            parts = d.split("/") if d else []
            for i in range(1, len(parts) + 1):
                dd = "/".join(parts[:i])
                if dd not in dirs:
                    dirs.add(dd)
                    ti = tarfile.TarInfo(dd)
                    ti.type, ti.mode, ti.mtime = tarfile.DIRTYPE, 0o755, 0
                    lt.addfile(ti)
            ti = tarfile.TarInfo((d + "/" if d else "") + ".wh." + b)
            ti.mode, ti.mtime, ti.size = 0o644, 0, 0
            lt.addfile(ti, io.BytesIO(b""))
    layer = lb.getvalue()
    lsha = hashlib.sha256(layer).hexdigest()

    config["rootfs"]["diff_ids"].append("sha256:" + lsha)
    config.setdefault("history", []).append(
        {"created": "2026-12-15T00:00:00Z", "created_by": "rm -rf " + " ".join("/" + p.strip("/") for p in paths)})
    cb = json.dumps(config, separators=(",", ":"), sort_keys=True).encode()
    csha = hashlib.sha256(cb).hexdigest()

    m2 = {"Config": csha + ".json", "RepoTags": [tag], "Layers": m["Layers"] + [lsha + "/layer.tar"]}
    with tarfile.open(out, "w", format=tarfile.PAX_FORMAT) as o:
        for e in inp:
            if e.name in ("manifest.json", m["Config"], "repositories"):
                continue
            o.addfile(e, inp.extractfile(e) if e.isfile() else None)

        def add(name: str, data: bytes) -> None:
            ti = tarfile.TarInfo(name)
            ti.size, ti.mode, ti.mtime = len(data), 0o644, 0
            o.addfile(ti, io.BytesIO(data))

        d = tarfile.TarInfo(lsha)
        d.type, d.mode, d.mtime = tarfile.DIRTYPE, 0o755, 0
        o.addfile(d)
        add(lsha + "/layer.tar", layer)
        add(csha + ".json", cb)
        add("manifest.json", json.dumps([m2]).encode())
    print(f"slim-image: {out}: {len(paths)} paths deleted, config sha256:{csha[:12]}")


if __name__ == "__main__":
    main()
