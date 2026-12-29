# Form limits and saved answers under hydo

OpnForm (github.com/OpnForm/OpnForm) is a form builder in Laravel. A queue worker stores the
answers, through Redis, in PostgreSQL. A form can have a limit of submissions
(`max_submissions_count`). This example runs the API, the worker, Redis, PostgreSQL, and nginx in
one guest. It tests two promises:

- A form takes no more submissions than its limit.
- Every answer that OpnForm acknowledges with "Form submission saved." is stored.

## The short answers

- **What was found?** Two bugs:
  - A form takes answers past its limit. The first run without faults stores 24 answers for a
    limit of 10.
  - Answers acknowledged as saved are lost when Redis stops before the worker stores them. A
    kill of Redis loses every answer in the queue.
- **Are they bugs?** Yes. The limit holds when the worker has stored the earlier answers. The
  answer says "saved" while it is only a job in Redis, which runs with its default persistence.
- **Where does the folder come from?** Bug campaign AB wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client and the checks of `hydo/tail.yaml`.

## The version

OpnForm v2.10.0, the published image `jhumanj/opnform-api:2.10.0`, with `redis:7` and
`postgres:16`. The Compose file is the repository's `docker-compose.yml` without the Nuxt client,
the country worker, and the scheduler. nginx serves the API only (`compose/nginx-api.conf`).

## The workload and the checks

- `first_ofc_init` registers the first user (`POST /api/register`) and creates two public forms
  with one text field: `LIM` with a limit of 10 submissions, and `DUR` without a limit.
- `parallel_driver_submit` sends 4 answers to `LIM` and 2 answers to `DUR` at once
  (`POST /api/forms/<slug>/answer`).
- `checks/final_forms` (`ofc check`) waits up to 90 s for the worker. It fails when `LIM` holds
  more submissions than 10, or when an answer to `DUR` acknowledged with 200 is not stored.
- `durable/hydo/` is the same setup with 4 answers to `DUR` only, so that the limit does not hide
  the second promise.

## How to run it

Run these commands in a clone of OpnForm at the tag `v2.10.0`, with hydo 0.16.0 and Docker:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/opnform/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=1 | run"
```

For the second promise, run `cp -r durable/hydo/. hydo/` before `hydo build`.

## The runs

All ran on GitHub's KVM runners with the published hydo 0.16.0 Linux release, installed with
`install.sh --no-module`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=1 \| run` | VIOLATION: 24 stored for a limit of 10 | `14136eb853d845b7` (three times) |
| `disk=none dseed=2 \| run` | VIOLATION: 24 stored for a limit of 10 | `1fe200a28bd640ba` (twice) |
| `disk=none dseed=1 \| run` with `--vcpus 4` | VIOLATION: 32 stored for a limit of 10 | `cc95672722eca8a0` (twice) |
| `durable/`: `disk=none dseed=1 \| run` | OK | `e4a5c532d12c48fd` (twice) |
| `durable/`: `disk=none dseed=0 \| run K=redis@3+1 W=ddb740e7,p1,q1,r150` | VIOLATION: 12 acknowledged answers not stored | `de9c148f433000d1` (twice) |
| `durable/`: `disk=none dseed=0 \| run W=ddb740e7,p1,q1,r150` | OK | `828667dae5b6f79d` (twice) |
| `durable/`: `disk=none dseed=0 \| run K=redis@3+1:term W=ddb740e7,p1,q1,r150` | OK: a graceful stop of Redis | `202d81dc864aa9fb` (twice) |
| `durable/`: `disk=none dseed=0 \| run K=db@2+4 W=efeb48a8,p1,q1,r600` | VIOLATION: 8 acknowledged answers not stored | `c874c66bae9bdb1e` (twice) |
| `durable/`: `disk=none dseed=0 \| run W=efeb48a8,p1,q1,r600` | OK | `7c42fe3fbcfd2222` (twice) |
| `durable/`: `disk=cut dseed=0 \| run C=10 W=9580664b,p2,q1,r150` | VIOLATION: acknowledged answers not stored | `23539f28f6eea70a` (twice, and in the exploration) |

An exploration of seeds 1 to 40 of `hydo/` exceeded the limit in every seed without a disk fault.
An exploration of seeds 1 to 40 of `durable/` found lost answers in three seeds without a disk
fault: 4, 13, and 21. Each of them kills Redis. All 9 power cuts on an honest disk lost answers too.
Seeds 41 to 80 of `durable/` with `--new-faults` found one more: seed 48 kills PostgreSQL, and the
answers that the worker runs while the database is down are lost. Kills of the API, the worker,
and nginx lost nothing, and neither did pauses, clock steps, and network faults. Seeds 1 to 20 of
`durable/` with 4 vCPUs gave the same picture. In seeds 1, 8, 9, 19, 29, and 34 the disk returned I/O errors, and in
seeds 7, 12, 24, 28, 31, and 32 it lost synced writes. Those failures are expected under such
disks.

## The cause of the limit

1. `AnswerFormRequest::authorize` (`api/app/Http/Requests/AnswerFormRequest.php`, line 45) asks
   the policy `answer`. The policy refuses when `max_number_of_submissions_reached`
   (`api/app/Policies/FormPolicy.php`, lines 126 to 131).
2. That attribute compares the limit with `submissions_count` (`api/app/Models/Forms/Form.php`,
   line 382). The count holds only completed rows of `form_submissions`, cached for 15 minutes
   (lines 278 to 289).
3. `PublicFormController::answer` dispatches `StoreFormSubmissionJob` to the queue
   (`api/app/Http/Controllers/Forms/PublicFormController.php`, line 177) and answers "Form
   submission saved." (line 182).
4. The worker writes the row later (`api/app/Jobs/Form/StoreFormSubmissionJob.php`, line 213), and
   only then forgets the cached count (`api/app/Listeners/Forms/InvalidateFormSubmissionCache.php`,
   line 21). Every answer before that sees a count below the limit.

## The cause of the lost answers

1. For a form without a payment, editable submissions, a PDF download, or a redirect URL, the
   controller only dispatches the job (`PublicFormController.php`, lines 159 to 178).
2. The job is an entry in Redis (`QUEUE_CONNECTION=redis`) until the worker runs it.
3. `redis:7` runs with `appendonly no` and `save 3600 1 300 100 60 10000`. A Redis that stops
   without a clean shutdown loses the entries written since its last snapshot.
4. `StoreFormSubmissionJob` sets no `$tries`, and `queue:work` runs each job once. A job that the
   worker runs while PostgreSQL is down is not run again. This path is not traced further.

## Without hydo

`native/probe.sh` starts the Compose setup on Docker and creates forms with a limit of 10. On a
GitHub `ubuntu-24.04` runner:

```text
15 answers, 2 s apart:                     11 x 200, then 403; 11 stored
15 answers, one right after another:       15 x 200; 15 stored
30 answers at once:                        30 x 200; 30 stored
40 answers at once, then Redis killed:     40 x 200; 0 stored
8 answers, worker stopped, Redis killed:   8 x 200; 0 stored
```

`native/dbdown.sh` kills PostgreSQL for 10 s right after 40 answers. One run stored 0 of the 40
answers and left `failed_jobs` empty. A second run stored all 40, so the loss on Docker depends
on the timing.
