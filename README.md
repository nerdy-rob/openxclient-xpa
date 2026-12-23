<p align="center">
  <img src="site/public/logo.svg" alt="OpenXClient" width="112" height="112">
</p>

<h1 align="center">OpenXClient</h1>

<p align="center">One front end for Milestone XProtect® in the browser.</p>

**OpenXClient is an independent open source project. Not affiliated with or endorsed by Milestone Systems A/S.
Milestone and XProtect are trademarks of Milestone Systems A/S.**

OpenXClient is a concept project for a new front end for **Milestone XProtect 2026**. Milestone's back end stays
as it is; OpenXClient is only the front end, and it merges the Web Client, the administration client
(Management Client) and the Smart Client into one single interface in the browser. It is open source (MIT), and
everyone is warmly invited to contribute: the goal is to build it together until it is feature complete. What is
still missing is listed item by item on the
[feature completeness](https://cacsjep.github.io/openxclient/project/feature-status/) page; how to help is in
[CONTRIBUTING.md](CONTRIBUTING.md).

One small Windows service, often on the management server, talks to Milestone and serves the page. Everyone signs
in with their own Milestone login, from any system with a current browser: Windows, Linux or macOS (tried with
Chrome and Edge). Administrators find users, roles and permissions, devices and hardware, camera settings,
servers, rules and events, licences, system status, work schedules and reports; operators live view, recordings, PTZ, exports and
alarms.

The website and the user guide are at `https://cacsjep.github.io/openxclient/`, built from [`site/`](site/)
(Astro Starlight); the installed product carries the same pages offline behind **Documentation** in the menu at
the top right.

## This fork: OpenXClient Assistant

This repository is a fork of [OpenXClient](https://github.com/Cacsjep/openxclient) 0.2.0 by Cacsjep and the
OpenXClient contributors. All credit for OpenXClient itself goes to them: everything else on this page describes
OpenXClient as it is there. This fork adds an assistant that understands plain questions, more reports and health
checks, and a few changes to existing pages, listed below. It is not affiliated with the OpenXClient maintainers or
with Milestone Systems. The added code is MIT like the rest; every change is also in [CHANGELOG.md](CHANGELOG.md).

**Download:** the [releases of this repository](https://github.com/nerdy-rob/openxclient-xpa/releases). The zip
`OpenXClient-Assistant-<version>-win-x64.zip` holds the installer, the assistant's model, its licence and
`Install.cmd`, which sets up both on one computer. The installer is not signed: check the download against
`SHA256SUMS.txt` of the same release.

### Added

**The assistant.** Press Ctrl+K, type a question in your own words and choose "Ask the assistant". A small
language model running on the computer of the OpenXClient service answers with a plan of steps. You see every step,
with the cameras, users or groups it found by name, and nothing changes until you press Run. The steps then run
through the normal OpenXClient pages with your own Milestone login, so Milestone still decides what you may do, and
each change is in Activity and in Milestone's audit log as usual.

- It can show cameras, camera groups and views, open alarms and pages, switch cameras on and off, rename cameras
  (also several at once by a pattern such as `Site A {n}`), put cameras into camera groups and take them out, add
  and remove users of roles and user groups, allow or stop basic users from signing in, set the frame rate of
  cameras, make a role with the rights live, archive or export, download the camera report and schedule reports.
- It answers how the system is at once, without a Run: which cameras are offline, not recording or have recording
  switched off, which storages are nearly full, which recording servers are not connected.
- It is careful: the whole plan is checked before the first step runs (a frame rate the camera does not take, two
  cameras with one new name, a role that exists already), it never puts users into an administrator role, and what
  it cannot do it refuses in a sentence.
- Nothing leaves the computer: the model runs in llama.cpp's server on the same machine as OpenXClient, and an
  administrator turns it on under Connection › Assistant. Without it, OpenXClient works exactly as before.
- The model is a fine-tune of [Qwen3-1.7B](https://huggingface.co/Qwen/Qwen3-1.7B) (Apache License 2.0; the licence
  travels with it as `MODEL-LICENSE.txt`). It answers in one to two seconds on a graphics card, and more slowly on
  a processor alone. In its own test it gets 77 of 79 questions right.

**Scheduled reports.** Roles and users, camera permissions (with or without disabled cameras), the camera report and
every health report below, written every day, every week on a chosen day or every month on a chosen day, at a set
time, into a folder of the service's computer. The Reports page lists the schedules, and you can add, change, switch
off and delete them there or ask the assistant ("every Monday at 7 save the camera report to D:\Reports").

**Health reports**, as CSV files you can open in Excel, written at once or on a schedule:

| Report | What it shows |
| --- | --- |
| Storage | Every storage and archive with its size, how much is used and free, and how long it keeps recordings. |
| Recording servers | Each server with its state, version, cameras online and offline, and bit rate. |
| Disabled devices | Every switched-off hardware, camera, microphone, speaker, input, output and metadata device. |
| Device counts | Per recording server: hardware and cameras, switched off, online, offline, not licensed and recording. |
| Open alarms | The alarms not yet closed, with state, priority and who has them. |
| Retention check | Per camera, how many days of recordings it really holds against what its storage promises, and cameras that recorded nothing in the last 24 hours. |
| Security check | Hardware reached over plain HTTP, with a password not changed for a year or never, or whose firmware Milestone does not know. |
| Models and firmware | Hardware grouped by maker, model and firmware, to see where one model runs several versions. |
| Naming check | Camera names that do not follow your pattern (such as `CAM-###-*`), and names two cameras share. |
| Camera clocks | Cameras whose pictures carry a time more than 5 seconds off, seen while they were watched live. |

**Saved alarm filters.** In the alarm list of the Viewing mode, save a state and a search under a name and put them
back with one press (up to 20, kept in your browser).

**One-step installation.** `Install.cmd` in the zip (`tools/install-assistant.ps1`) installs OpenXClient, the model
and llama.cpp's server on one computer, checks every download against its checksum, and starts the assistant's
helper with Windows. `-Remove` takes the helper away again.

### Next release

Not in 0.3.0 yet; built and tried on a lab, and in the next release.

**Camera report page.** Devices › Camera report shows every camera you may see in one table: state, recording
server, hardware, resolution, frames per second, bit rate, storage its recordings use, whether it records, and how
long it was down in the last day, week or 30 days. Sort by any column, filter by state, search, download as CSV, and
press a row to open the camera.

**Camera downtime.** The service checks the cameras once a minute, also while nobody has OpenXClient open, and
writes down when a camera goes offline and when it is back (kept 90 days). It needs nothing from Milestone's logs, and
counts from the moment this version is installed. You see it in the camera report and in the report "Camera downtime".

**Alarm figures on the Overview.** A card Alarms with the New, In progress and On hold alarms (each opens the alarm
list with that filter), the open alarms by priority, those raised in the last day and week, and the oldest New one.

**More answers of the assistant:** which cameras' recordings use the most space, and which cameras were down in the
last week. **A health report Camera downtime:** every outage of the last 30 days, when it began, when it ended and how
long it lasted.

**A newer model (round 10):** 78 of 82 in its own test (round 8 of 0.3.0: 77), and it acts where it should do
nothing less often (2 of 94 held-out questions, against 7).

### Changed

- **Overview:** the Cameras card has two more entries, "Online, not recording now" (normal for cameras that record
  on motion) and "Recording switched off" (a warning), each opening the list of those cameras; the cameras figure
  counts the ones with recording off.
- **Camera report:** a column "Recording switched on".
- **Reports page:** the one daily report of roles and users became the first of the scheduled reports (your old
  time is kept); the page refreshes every 20 seconds while it is open, so reports written meanwhile appear.
- **Smart bar:** "Ask the assistant…" and "Ask the assistant: …" for what you typed, only while the assistant is
  set up.
- **Connection page:** a section Assistant, where an administrator enters the address of the helper.

### Not changed

Signing in, roles and permissions, live view, playback, export, rules and everything else work as in OpenXClient
0.2.0. Who signs in needs a role in Milestone that allows Connect and Read under Management Server, as there; without
it the sign-in says so. The fork supports Milestone XProtect 2026 like OpenXClient, and its reports were also tried
on XProtect 2025 R3.

## Why

- **In the browser.** One service for everybody; nothing on the administrator's computer.
- **Your own login.** What you read and change goes to Milestone with your user. Milestone decides, and its
  audit log shows you.
- **Things Management Client does not have.** The effective permissions of a role on every device in one grid,
  with where each one comes from; role templates; user groups for basic users; work schedules that let guards
  sign in during their shift only; a daily report of roles and users; a log that says who did what.

## Install

You need Milestone XProtect 2026 R1 or R2, a 64-bit Windows computer for the service (often the management
server) and a Milestone basic user in the Administrators role as the service account.

1. **Run the installer.** Download `OpenXClient-<version>-win-x64.msi` from the
   [releases](https://github.com/Cacsjep/openxclient/releases) (the newest one that is not a pre-release)
   and run it. It installs the service
   `OpenXClient` on port 5290, opens the firewall for it on Domain and Private networks and puts
   "OpenXClient" into the Start menu and onto the desktop. The installer is
   not signed yet; check your download against `SHA256SUMS.txt` of the release.
2. **Store the service account.** On that computer open `https://localhost:5290` and enter the address of the
   management server and the service account.
3. **Sign in.** From any computer open `https://<computer>:5290` and sign in with your own Milestone user.

Settings on the `msiexec` command line: `PORT=5290`, `INSTALLFOLDER=...`, `FIREWALLPUBLIC=1` (open the port on
networks Windows holds for public too), `DESKTOPSHORTCUT=0` (no entry on the desktop). Details, the certificate, update and uninstall:
[Installation](site/src/content/docs/start/installation.md).

## What is built

| Area | |
| --- | --- |
| Overview and system status | Built |
| Devices and device groups (all six kinds) | Built; settings pages for cameras and hardware |
| Hardware: add with a scan, replace, move, update, remove, password | Built |
| Camera settings: info, settings, streams, record, motion, events, client, privacy | Built |
| Servers: recording servers, storage, failover, mobile server; licence pages | Built; licence activation not built |
| Roles: overall security, device and group permissions with their origin, templates | Built |
| Basic users, user groups, work schedules | Built |
| Reports, Activity, own log, server report, Milestone audit and system log | Built |
| Viewing mode: live, views, archive with timeline, PTZ, snapshot, export to MP4, Matroska or still images | Built; export without audio, at most 16 cameras and 24 hours |
| Own certificate, installable as an app | Built |
| Rules and events: rules, alarm definitions, user-defined, analytics and generic events, time and notification profiles | Built |
| XVideo-Wall: cameras or a view in the Viewing mode of chosen users when an event comes | Built |
| Alarms in the Viewing mode: list, acknowledge, hold, close, assign, change the priority, comment | Built |
| Sign-in with Windows (AD) accounts | Built |
| Smart Wall, client profiles | Not planned today |

The complete comparison with Management Client, item by item, is the page *Feature completeness* of the docs
(`site/src/data/features.json`).

## For developers

One Rust service (`src/`, axum) with a web UI of plain ES modules (`web/`, no build step), a WiX installer
(`installer/`) and the website with the docs (`site/`, Astro Starlight).

```powershell
# https://127.0.0.1:5291, reads web/ from disk, with a data folder of its own
cargo run --locked -- --listen 127.0.0.1:5291 --data "$env:TEMP\oxc-dev"
cargo test --locked
```

- [AGENTS.md](AGENTS.md): architecture, conventions, the security model, what is known about Milestone's APIs
  and the safety rules for working against a real system.
- [CONTRIBUTING.md](CONTRIBUTING.md): build, run, test, and the rules for changes.
- [RELEASING.md](RELEASING.md): versions, tags and what the workflows do.
- [SECURITY.md](SECURITY.md): how to report a security problem.
- [CHANGELOG.md](CHANGELOG.md)

## Licence

MIT, see [LICENSE](LICENSE). The UI kit in `web/kit/` has its own MIT licence file.

OpenXClient is not affiliated with, sponsored by or endorsed by Milestone Systems A/S. Milestone and XProtect are
trademarks of Milestone Systems A/S. OpenXClient comes without warranty and without commercial support from any company: help comes from the community
through GitHub issues. Try it on a test system first.
