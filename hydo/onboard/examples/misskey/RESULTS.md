# Single-choice polls under hydo

Misskey (github.com/misskey-dev/misskey) is a social network server in Node.js with PostgreSQL and
Redis. A note can hold a poll, and a poll with `multiple: false` takes one vote from each user.
This example runs the server, its database, and Redis in one guest. The promise under test: a
single-choice poll counts each user once.

## The short answers

- **What was found?** Two votes of one user that arrive at the same moment are both counted. The
  first run without faults counts 8 votes from 4 users in a poll. On Docker without hydo, 19 users
  who each send two votes at once give up to 3 users with two votes.
- **Is it a bug?** Yes. Two votes one after the other give 204, then 400 `ALREADY_VOTED`.
- **Where does the folder come from?** Bug campaign AB wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client and the checks of `hydo/tail.yaml`.

## The version

Misskey 2026.12.1 runs from the published image `misskey/misskey:2026.12.1` (Node.js 26.15.1).
PostgreSQL 18 and Redis 7 run beside it. The Compose file is the repository's `compose_example.yml` with the
published image instead of a local build. Its configuration is in `compose/misskey-config/`.

## The workload and the checks

- `first_mkc_init` creates the administrator, the first account, and 8 users with
  `POST /api/admin/accounts/create`.
- `parallel_driver_vote` lets the administrator post a note with a single-choice poll. Then 4
  users each send a vote for choice 0 and a vote for choice 1 at the same moment
  (`POST /api/notes/polls/vote`).
- `checks/final_polls` (`mkc check`) fails when one user has two acknowledged votes in a poll, or
  when a poll counts more votes than voters (`POST /api/notes/show`).
- `serial/hydo/` is the same setup with each user's two votes one after the other, as the
  contrast.

## How to run it

Run these commands in a clone of Misskey at the tag `2026.12.1`, with hydo 0.16.0 and Docker:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/misskey/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=1 | run"
```

For the contrast, run `cp -r serial/hydo/. hydo/` before `hydo build`.

## The runs

All ran on GitHub's KVM runners with the published hydo 0.16.0 Linux release, installed with
`install.sh --no-module`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=1 \| run` | VIOLATION: 59 of 80 user votes acknowledged twice | `c97b94a0560cc2e2` (three times) |
| `disk=none dseed=2 \| run` | VIOLATION: every poll counts more votes than voters | `6e8b4f16489b2d9b` (twice) |
| `disk=none dseed=1 \| run` with `--vcpus 4` | VIOLATION: polls count more votes than voters | `7f08154ca72a862e` (twice) |
| `serial/`: `disk=none dseed=1 \| run` | OK | `3ed4316523d83776` (three times) |
| `serial/`: `disk=none dseed=2 \| run` | OK | `deaa97644b5e66e3` (twice) |

An exploration of seeds 1 to 40 used an earlier client. It found the same violation in every seed
without a disk fault and in every power cut on an honest disk. In seeds 1, 8, 9, 19, and 29 the
disk returned I/O errors, and in seeds 7 and 24 it lost synced writes. These disks stopped
PostgreSQL, which is expected under such faults.

## The cause

1. `notes/polls/vote` (`packages/backend/src/server/api/endpoints/notes/polls/vote.ts`, lines 138
   to 150) reads the user's votes on the note and refuses when there is one.
2. It then inserts the vote (line 154) and increments `votes[choice]` (line 163). No lock covers
   the read and the insert.
3. The only unique index of `poll_vote` is `(userId, noteId, choice)`
   (`packages/backend/src/models/PollVote.ts`, line 12). Two votes for two different choices both
   pass step 1 and both fit the index.
4. `PollService.vote` (`packages/backend/src/core/PollService.ts`, lines 45 to 84), which counts
   the votes of remote users, has the same read and insert.

## Without hydo

`native/probe.sh` starts the Compose setup, creates 20 users, and posts single-choice polls. On a
GitHub `ubuntu-24.04` runner:

```text
one user, choice 0 then choice 1:             204, then 400 ALREADY_VOTED
19 users, choices 0 and 1 at once (round 1):  1 user with two votes, poll counts {9,11,0}
19 users, choices 0 and 1 at once (round 2):  3 users with two votes, poll counts {9,13,0}
19 users, choices 0 and 1 at once (round 3):  0 users with two votes, poll counts {9,10,0}
```
