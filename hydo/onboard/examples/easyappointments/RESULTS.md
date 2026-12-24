# `Easy!Appointments` under hydo

`Easy!Appointments` (github.com/alextselegidis/easyappointments) is a self-hosted web scheduler in
PHP with MySQL. Customers book appointments with a provider on its public booking page. This
example runs its production Docker image with MySQL 8.0 in one guest. The promise under test is a
count: a slot of a service with one attendant holds at most one appointment.

## The short answers

- **What was found?** Customers who book the same free slot at the same time all get an
  appointment (section "Two bookings of one slot"). hydo found it in the first run, without a
  fault. The project fixed it on its `develop` branch on 2026-12-01 (`234cb62b`), after the newest
  release, so no report was written.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign X. It found only hydo-sql's workloads on MySQL and left the app's own API
  out, so the campaign wrote the test client `eac` (`hydo-client/`) by hand.

## The version

`Easy!Appointments` 1.6.1, the newest release (tag `1.6.1`, 2026-10-19). The image is
`alextselegidis/easyappointments:1.6.1`, pinned in `hydo-compose.lock.json`.
`compose/docker-compose.yml` is the Compose file of the image's README
(github.com/alextselegidis/easyappointments-docker), with MySQL 8.0.

## The workload and the checks

- `first_eac_init` runs the web installation (`installation/perform`). It makes an administrator,
  the service "Service" (30 minutes, one attendant) and its provider Jane Doe.
- Each `parallel_driver_book` books a slot of 2026-12-28 at 09:00, 10:00 or 11:00 with the public
  booking page's request (`POST booking/register`). Up to three bookings run at once.
- `checks/final_one_booking_per_slot` lists the appointments through the administrator's REST API
  and fails when one start time of the provider holds two.
- The messages check `bookings` reads every confirmed booking back as an appointment.

Build the client with `sh build.sh` (Go 1.22 or newer) before `hydo build`.

## How to run it

Run these commands in a clone of `Easy!Appointments` at the tag `1.6.1`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/easyappointments/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none | run"
```

## Two bookings of one slot

**The runs.** The run without faults fails:
`VIOLATION [one_booking_per_slot] the slot 2026-12-28 09:00:00 has 2 appointments` (fingerprint
`6f40cffa7e82ae47` for `disk=none dseed=1 | run`). The explorations stopped there, because every run
fails the same way.

**The cause.** `Booking::register()` (`application/controllers/Booking.php` at `1.6.1`) checks the
slot with `check_datetime_availability()` (line 449) and inserts the appointment with
`appointments_model->save()` (line 567) much later, with no lock between the two. Two requests
that run at the same time both see the slot free.

**Without hydo.** `native/book-at-once.sh` sends six bookings of one free slot at the same time
with curl. On a GitHub `ubuntu-24.04` runner five of the six answered `200`, and the slot held 5
appointments. In an earlier probe, five slots got 6, 5, 6, 4, and 5 appointments.

**Upstream.** Commit `234cb62b` on `develop` (2026-12-01) takes a MySQL named lock around
the check and the insert. Its title is "Serialize public bookings so that concurrent requests
cannot double-book the same slot." No release has it yet.

## Gaps of hydo that this example showed

- `hydo onboard --auto` proposed the OpenAPI description's `POST /customers` and left it out, so the
  plan wrote only to MySQL with hydo-sql. The app's own write, a booking, is not in the
  OpenAPI description, and it needs the web installation first.
- `hydo-build` warned that the image's `/var/www/html` needs a writable mount, but `--auto` did not
  add one. Its run without faults passed, but that run wrote only to MySQL and never used the
  app. The folder adds a tmpfs there, as Docker's writable container layer gives.
