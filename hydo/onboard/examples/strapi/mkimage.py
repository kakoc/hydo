#!/usr/bin/env python3
"""Add one layer to a Docker archive (docker save's format), as the Dockerfile of Strapi's
deployment guide adds the app to node:22: mkimage.py BASE.tar DIR DEST OUT.tar REF

The layer holds DIR at DEST, owned by the image's user node (1000:1000), with every time at 0,
so the same tree gives the same bytes. The config gets the guide's WORKDIR, ENV, USER and CMD.
"""
import hashlib
import io
import json
import os
import sys
import tarfile

base, src, dest, out, ref = sys.argv[1:6]


def layer_bytes():
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as t:
        parts = dest.strip("/").split("/")
        for i in range(1, len(parts)):
            ti = tarfile.TarInfo("/".join(parts[:i]))
            ti.type, ti.mode, ti.mtime = tarfile.DIRTYPE, 0o755, 0
            t.addfile(ti)
        for root, dirs, files in os.walk(src):
            dirs.sort()
            rel = os.path.relpath(root, src)
            names = [""] if rel == "." else [rel]
            for n in names + [os.path.join(rel, f) if rel != "." else f for f in sorted(files)]:
                p = os.path.join(src, n) if n else src
                arc = dest.strip("/") + ("/" + n if n else "")
                ti = t.gettarinfo(p, arc)
                ti.uid = ti.gid = 1000
                ti.uname = ti.gname = "node"
                ti.mtime = 0
                if ti.isreg():
                    with open(p, "rb") as f:
                        t.addfile(ti, f)
                else:
                    t.addfile(ti)
            # symlinked directories are not descended (os.walk's default); add them as links
            for d in list(dirs):
                p = os.path.join(root, d)
                if os.path.islink(p):
                    n = os.path.relpath(p, src)
                    ti = t.gettarinfo(p, dest.strip("/") + "/" + n)
                    ti.uid = ti.gid = 1000
                    ti.mtime = 0
                    t.addfile(ti)
    return buf.getvalue()


with tarfile.open(base) as b:
    manifest = json.load(b.extractfile("manifest.json"))
    m = manifest[0]
    config = json.load(b.extractfile(m["Config"]))
    members = {x.name: b.extractfile(x).read() for x in b.getmembers() if x.isreg()}

layer = layer_bytes()
lid = hashlib.sha256(layer).hexdigest()
config["rootfs"]["diff_ids"].append("sha256:" + lid)
c = config["config"]
c["WorkingDir"] = dest
c["User"] = "node"
c["Env"] = [e for e in c.get("Env", []) if not e.startswith("PATH=")] + [
    "PATH=" + dest + "/node_modules/.bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
    "NODE_ENV=production",
]
c["Cmd"] = ["npm", "run", "start"]
c["ExposedPorts"] = {"1337/tcp": {}}
config.setdefault("history", []).append({"created_by": "mkimage.py: COPY the app", "empty_layer": False})
cb = json.dumps(config, sort_keys=True, separators=(",", ":")).encode()
cid = hashlib.sha256(cb).hexdigest()
new = {"Config": cid + ".json", "RepoTags": [ref], "Layers": m["Layers"] + [lid + ".tar"]}

with tarfile.open(out + ".part", "w", format=tarfile.PAX_FORMAT) as o:
    def put(name, data):
        ti = tarfile.TarInfo(name)
        ti.size, ti.mode, ti.mtime = len(data), 0o644, 0
        o.addfile(ti, io.BytesIO(data))
    put("manifest.json", json.dumps([new], separators=(",", ":")).encode())
    put(cid + ".json", cb)
    for l in m["Layers"]:
        put(l, members[l])
    put(lid + ".tar", layer)
os.rename(out + ".part", out)
print("%s: config sha256:%s, layer sha256:%s (%d MiB)" % (out, cid, lid, len(layer) >> 20))
