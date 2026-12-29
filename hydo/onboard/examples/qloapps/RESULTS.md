# Hotel bookings under hydo

QloApps (github.com/Qloapps/QloApps) is a hotel booking system in PHP with MySQL. A booking holds a
room of a room type for a range of nights. When no room is free, QloApps marks the booking as a
back order (`is_back_order`), and the bookings API refuses it. This example runs QloApps in its
official image in one guest. The promise under test: no room goes to two guests for one night, and
a night holds no more bookings than the room type has rooms.

## The short answers

- **What was found?** Bookings at the same moment give one room to several guests. The first run
  without faults saves all 120 bookings of 20 bursts, 6 bookings per night for 5 rooms, and room 1
  goes to 5 guests on the first night. On Docker without hydo, 12 bookings at once for one night
  give 12 bookings on 5 rooms.
- **Is it a bug?** Yes. One booking after another stops at 5. QloApps refuses the next with
  `Requested room(s) not available.`
- **Where does the folder come from?** Bug campaign AB wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client and the checks of `hydo/tail.yaml`.

## The version

QloApps 1.8.0, the official image `webkul/qloapps_docker:1.8.0` (Ubuntu 24.04, PHP 8.4, MySQL 8.0).
The Compose file changes two lines of the image's entrypoint:

- Apache starts with its binary (`/usr/sbin/apache2 -k start`). `service apache2 start` hands over
  to `systemctl`, which under hydo prints `Running in chroot, ignoring command 'start'` and starts
  nothing.
- sshd does not start, because the test does not use it.

The image's own entrypoint also works with `pid_namespace: true` on the service, which starts it
as process 1 of a PID namespace of its own. A test run of that setup, `disk=none dseed=1 | run`,
gave the same violation three times (`4b17e944170373af`).

## The workload and the checks

- `first_qlo_install` installs QloApps with its command-line installer and the demo hotel (room
  type 1 has 5 rooms). It enables the webservice with a key that may use the bookings API.
- `parallel_driver_book` lets 6 guests book room type 1 for the same night at once
  (`POST /webservice/dispatcher.php?url=bookings`). The night is 2027-03-01 plus the command's
  number of days.
- `checks/final_rooms` reads `qlo_htl_booking_detail` in MySQL. It fails when a room has two
  bookings for one night without the back-order flag, or when a night holds more than 5 bookings.
- `serial/hydo/` is the same setup with the 6 guests one after the other, as the contrast.

Every booking that the API saves answers 500 with `Undefined variable $useTax`
(`classes/webservice/WebserviceSpecificManagementBookings.php`, line 3922). The client counts these
answers as unknown, and the check reads the bookings from MySQL.

## How to run it

Run these commands in a clone of QloApps at the tag `v1.8.0`, with hydo 0.16.0 and Docker:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/qloapps/. .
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
| `disk=none dseed=1 \| run` | VIOLATION: 6 bookings per night for 5 rooms | `15045f5bbcab21f3` (three times) |
| `disk=none dseed=2 \| run` | VIOLATION: 6 bookings per night for 5 rooms | `e681dae7c44888be` (twice) |
| `disk=none dseed=1 \| run` with `--vcpus 4` | VIOLATION: 6 bookings per night for 5 rooms | `5fe4e65422f52bfa` (twice) |
| `serial/`: `disk=none dseed=1 \| run` | OK | `79a96af2b84f1d04` (three times) |
| `serial/`: `disk=none dseed=2 \| run` | OK | `efeee2fab19a1cc5` (twice) |

An exploration of seeds 1 to 40 found the same violation in every seed without a disk fault and
in every power cut on an honest disk. In seeds 1, 8, 9, 19, 29, and 34 the disk returned I/O errors,
and in seeds 12, 24, 31, and 32 it lost synced writes. These disks stopped MySQL, which is expected
under such faults. The exploration was stopped while it shrank the failures, after all 40 seeds had
run.

## The cause

1. The bookings API checks the free rooms first (`validateRequestedRoomTypes`,
   `classes/webservice/WebserviceSpecificManagementBookings.php`, lines 741 to 780).
2. `PaymentModule::validateOrder` (`classes/PaymentModule.php`, lines 796 to 840) asks
   `HotelBookingDetail::getBookingData` for the free rooms of the night. It keeps the cart's room
   when it is free, takes another free room, or sets `is_back_order = 1`.
3. The booking row is saved at line 935 (`$objBookingDetail->save()`). No lock covers steps 1 to
   3, so concurrent orders read the same free rooms and keep the same room.

## Without hydo

`native/probe.sh` runs the image with its own entrypoint on Docker, installs QloApps, enables the
webservice, and books room type 1 (5 rooms). On a GitHub `ubuntu-24.04` runner:

```text
7 bookings one after another:  5 saved, then 404 "Requested room(s) not available."
12 at once, 2027-03-10:        12 bookings, 8 without back order, 5 rooms; rooms 1, 3, 5 twice
12 at once, 2027-04-02:        12 bookings, 9 without back order, 5 rooms; rooms 1, 2, 4, 5 twice
12 at once, 2027-04-03:        12 bookings, 8 without back order, 5 rooms; room 1 twice, room 3 three times
```
