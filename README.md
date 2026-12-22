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

This repository is a fork of [Cacsjep/openxclient](https://github.com/Cacsjep/openxclient) 0.2.0. Everything above
and below describes OpenXClient as it is there; this fork adds the following. Its releases are in
[this repository's releases](https://github.com/nerdy-rob/openxclient-xpa/releases), with the zip
`OpenXClient-Assistant-<version>-win-x64.zip` (installer, model and `Install.cmd`).

- **The assistant.** Ask in your own words from the smart bar ("Ask the assistant…"): a small language model that
  runs on the computer of the service (a llama.cpp server, nothing leaves the computer) answers with a plan of
  OpenXClient steps, which you check and then run with your own login. It shows cameras, groups and views, opens
  pages, switches cameras on and off, renames cameras (also several by a pattern), puts cameras into camera
  groups and takes them out, adds and removes users of roles and user groups, sets the frame rate, makes a role
  with the rights live, archive or export, downloads the camera report and schedules reports. It never puts
  users into an administrator role, and what it cannot do it refuses in a sentence.
- **Health answers.** The assistant also answers how the system is, at once and without a Run: which cameras are
  offline, not recording or have recording switched off, which storages are nearly full, which recording servers
  are not connected.
- **Scheduled reports.** Roles and users, camera permissions, the camera report and every health report, every
  day, every week on a day or every month on a day, into a local folder.
- **Health reports** as CSV, written now or on a schedule: storage, recording servers, disabled devices, device
  counts, open alarms, the retention check (days of recordings each camera holds against what its storage
  promises), the security check (hardware over HTTP, old passwords, unknown firmware), models and firmware, the
  naming check (camera names against a pattern such as `CAM-###-*`, and names used twice) and camera clocks.
- **Overview:** cameras that are online but not recording now, and cameras whose recording is switched off.
- **Saved alarm filters:** a state and a search of the alarm list under a name.
- `tools/install-assistant.ps1` (and `Install.cmd` in the zip) installs OpenXClient, the model and llama.cpp's
  server on one computer and starts the helper with Windows.

Who signs in needs a role in Milestone that allows Connect and Read under Management Server, as in upstream
OpenXClient; without it the sign-in says so.

The model is a fine-tune of [Qwen3-1.7B](https://huggingface.co/Qwen/Qwen3-1.7B) (Apache License 2.0; the licence
travels with it as `MODEL-LICENSE.txt`). This fork is not affiliated with the OpenXClient project's maintainers or
with Milestone Systems; the code added here is MIT like the rest. The changes are listed in
[CHANGELOG.md](CHANGELOG.md).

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
