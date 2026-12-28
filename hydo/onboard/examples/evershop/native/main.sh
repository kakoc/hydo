#!/bin/bash
# The oversell probe on EverShop's default branch dev at commit 935c5b568c7a: build the image on
# the runner, then run native/probe.sh against it (docker-compose.yml names that image).
cd "$(dirname "$0")/.."
git clone -q https://github.com/evershopcommerce/evershop.git src-main && git -C src-main checkout -q 935c5b568c7aa281b9aa309bcf7ad6c3fb72d6fb
git -C src-main log --oneline -1
timeout 1500 docker build -q -t evershop-dev:935c5b568c7a src-main 2>&1 | tail -3
bash native/probe.sh
