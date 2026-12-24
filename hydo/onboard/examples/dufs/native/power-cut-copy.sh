#!/bin/bash
# power-cut-copy.sh: Dufs v0.48.0 from its Docker image (README: sigoden/dufs /data -A) without
# hydo. The served folder is an ext4 file system on a loop device. One file and a sync, then five
# uploads with PUT; a copy of the device file made at once stands for the disk at a power loss, a
# copy made after sync for a clean shutdown. Needs Docker, sudo for mount, and Linux.
set -u
W=$(mktemp -d); cd "$W"
truncate -s 256M data.img && mkfs.ext4 -q data.img
mkdir srv && sudo mount -o loop data.img srv
docker run -d --name dufs-cut -p 127.0.0.1:5000:5000 -v "$W/srv:/data" sigoden/dufs:v0.48.0 /data -A > /dev/null
for _ in $(seq 1 30); do curl -fs -o /dev/null localhost:5000/ && break; sleep 1; done
curl -s -o /dev/null -w 'PUT first.txt: %{http_code}\n' -T /etc/hostname localhost:5000/first.txt
sync; sleep 1   # the folder and a first file are on the disk before the new uploads
for i in 1 2 3 4 5; do
  head -c 20000 /dev/urandom > f$i.bin
  curl -s -o /dev/null -w "PUT f$i.bin: %{http_code}\n" -T f$i.bin localhost:5000/f$i.bin
done
curl -s localhost:5000/f5.bin | wc -c | sed 's/^/GET f5.bin: bytes /'
cp --sparse=always data.img cut.img     # the disk as a power loss leaves it
sync; sleep 1
cp --sparse=always data.img synced.img
for c in cut synced; do
  mkdir -p m-$c && sudo mount -o loop $c.img m-$c
  echo "== the copy $c:"; sudo ls -l m-$c | grep -v lost+found
  sudo umount m-$c
done
docker rm -f dufs-cut > /dev/null; sudo umount srv; cd /; rm -rf "$W"
