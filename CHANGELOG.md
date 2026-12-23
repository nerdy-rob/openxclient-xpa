# Changelog

Notable changes to OpenXClient, newest first. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
versions: [Semantic Versioning](https://semver.org/). New changes go under **Unreleased**; a release renames that
section to its version and date, and the release workflow copies it into the GitHub release. Each entry is one
short line in plain words (what the user gets, not how).

## [Unreleased]

### Added

- The camera report as a page under Devices: every camera in one table that sorts by state, server, picture, bit rate, the space its recordings use and its downtime.
- Camera downtime: the service notes when each camera goes down and comes back, also while nobody has OpenXClient open, and keeps it 90 days; as a column of the camera report and as a report.
- The Overview counts the alarms: new, in progress and on hold, by priority, raised in the last day and week; each opens the alarm list.
- The assistant answers which cameras use the most space and which were down in the last week.

### Changed

- The system status is checked once a minute while nobody looks at it (for the downtime of cameras).
- The assistant's model is the one of round 10 (78 of 82 in the fixed test, against 77 of round 8; it acts where it should do nothing 2 times of 94, against 7).

## [0.3.0] - 2026-12-23

The first public release of the fork with the assistant ("OpenXClient Assistant 0.3.0"). The zip OpenXClient-Assistant-…-win-x64.zip holds the installer, the assistant's model of round 8, its licence and Install.cmd. The installer is not signed: check the download against SHA256SUMS.txt.

### Added

- The assistant answers how the system is: which cameras are offline or not recording, which storages are nearly full, which recording servers are not connected. It can schedule the new reports too.
- Saved alarm filters: a state and a search of the alarm list under a name, put back with one press.
- Camera clocks: cameras whose pictures carry a time more than 5 seconds off, as a report.
- The naming check: camera names against a pattern such as CAM-###-*, and names two cameras share, as a report.
- A report of the hardware by maker, model and firmware version.
- The security check: hardware reached over HTTP, with an old password or an unknown firmware, as a report.
- The retention check: per camera how many days of recordings it holds against what its storage promises, as a report written now or on a schedule.
- Health reports as CSV files, written now or on a schedule: storage, recording servers, disabled devices, device counts and open alarms.
- The Overview names cameras that are online but not recording now, and cameras whose recording is switched off; the camera report has a column for it.

### Changed

- The assistant's model is the one of round 8: it answers the health questions and gets more questions right (77 of 79 in the fixed test, against 60 of round 7 in the same run).
- The zip of the assistant carries MODEL-LICENSE.txt, the licence of Qwen3-1.7B (Apache 2.0) that the model is made from.
- The README says what this fork adds to OpenXClient 0.2.0.
- Install.cmd waits up to 10 minutes for the assistant's first start (it took over 4 minutes on a new computer) and ends with the script's exit code.

## [0.2.1-beta.2] - 2026-12-18

The second beta of the fork with the assistant ("OpenXClient Assistant beta v0.2"), for testing with a small audience: try it on a test system, not on a production one. The zip OpenXClient-Assistant-…-win-x64.zip carries the round 7 model.

### Added

- Scheduled reports: roles and users, camera permissions (with or without disabled cameras) and the camera report, every day, every week on a day or every month on a day, at a time, into the report folder. The Reports page lists them, adds, changes, switches and deletes them. The daily report of before is the first schedule.
- The assistant schedules a report ("every Monday at 7 save the camera report to D:\Reports"); its plan names the report, how often, the time and the folder before Run.

### Changed

- The assistant takes "All non administrators" and "All non-admins" as it takes "All non-administrators", refuses a rename to the name a camera has, and shows "Run the rest" only once a step has run.
- The assistant's model is the one of round 7: it schedules reports and gets more questions right (61 of 68 in the fixed test, against 54 of round 6).
- The Reports page shows a report written by a schedule or a schedule the assistant added without a reload.

### Removed

- The smart bar command Assistant, which opened the separate XProtect Assistant app; "Ask the assistant…" stays.

## [0.2.1-beta.1] - 2026-12-18

A beta of the fork with the assistant ("OpenXClient Assistant beta v0.1"), for testing with a small audience: try it on a test system, not on a production one. The zip OpenXClient-Assistant-…-win-x64.zip carries the round 6 model.

### Added

- The assistant downloads the camera report (every camera with its state, recording server, hardware, address and stream) as CSV.
- The assistant sets the frame rate of cameras, renames several cameras by a pattern such as "Site A {n}", and makes a role with the rights live, archive or export; "All non-administrators" names every user who is in no administrator role.
- A plan of the assistant is checked whole before its first step runs: a frame rate the camera does not take, two cameras with one new name or a role that exists already stop it before anything changes.
- The assistant never puts users into an administrator role; that is done on the role's page.

### Changed

- The assistant's model is the one of round 6: it knows the new actions and refuses more of what it cannot do.

## [0.2.0-assistant.1] - 2026-12-17

A pre-release of the fork with the assistant. The zip OpenXClient-Assistant-…-win-x64.zip holds the installer, the assistant's model and Install.cmd, which sets up both on one computer.

### Added

- Install.cmd (tools\install-assistant.ps1) installs OpenXClient, the assistant's model and llama.cpp's server on one computer and starts the helper with Windows.
- The smart bar has the command Assistant, which opens XProtect Assistant in a new tab when OpenXClient is opened on the computer where both run.
- The assistant: ask in your own words from the smart bar, check the plan of steps it answers with, and run it. Its helper (a llama.cpp server) runs on the computer of the service, and an administrator enters its address under Connection.

## [0.2.0] - 2026-12-16

### Added

- Microphones, speakers, metadata, inputs and outputs have a page with their settings, as cameras have, and are renamed, enabled and disabled from the tree, their group and their hardware.
- An output is activated, deactivated or triggered by hand from its menu or its page, after a question, by who may in Milestone.
- PTZ presets: a pin icon on a PTZ camera in Live sends it to a preset; presets are saved, renamed, set to another position, made the default, locked and deleted there and on the tab Presets of the camera page.
- Patrolling profiles of a PTZ camera are made of its presets, changed and deleted on the tab Presets of the camera page, and started and stopped from the menu of the live picture.
- Archives of a recording storage are added, changed and deleted on the Storage tab of the recording server: size, retention time, daily schedule, reduced frame rate; whatever costs recordings is asked about first.
- The Storage tab shows each storage as what happens to a recording: recorded, moved to its archives, deleted, with the time and the schedule at each step.
- Alarms are assigned to anybody who may see them, or to nobody, and their priority is changed, for one alarm or several.
- A sound for a new alarm, off unless you switch it on in the Client Settings.
- Activity, Log and Milestone's audit and system log can be downloaded as CSV, with the search, filters, level and range that are set.
- A basic user can be asked to set a new password at the next sign-in, and sets it on the sign-in page.
- Sign in with a Windows account (`DOMAIN\name`, `name@domain` or `.\name`), also as the service account.
- Sign in through an external identity provider, such as Microsoft Entra ID: a button on the sign-in card leads to it.
- The identity provider, its claims and the claims of a role are set up under Security, with the two addresses to enter elsewhere.
- Documentation: a press on a picture opens it large; on a phone it can be read and moved around.

### Changed

- An export of one video file comes as a ZIP with `export.txt` too, so whoever receives it can see who exported it and check its SHA-256.
- The entry "Export created" in Activity has the SHA-256 of every video file, so a file can be matched to its export after that was downloaded and deleted.

### Fixed

- The list of alarms no longer shows a change undone for a few seconds when an older answer came in late.
- Removing a recording storage says what Milestone does: it deletes the storage's folder with the recordings in it, and its archives.

## [0.1.0] - 2026-12-16

The first release. For Milestone XProtect 2026. The installer is not signed, so Windows warns at the download:
compare the file with `SHA256SUMS.txt`. Before this release the project was developed in private under another
name ("Milestone Commander"); nothing was published under that name.

### Added

- Sign in with your own Milestone basic user; Milestone decides what you may see and change.
- A feature completeness sheet in the documentation: every row of what Milestone's clients offer, with its status, the effort of what is missing, what cannot be built, what only OpenXClient has, and a percentage reckoned from the rows.
- A service account, stored once on the computer of the service, for work schedules, reports and status.
- Overview: four figures in one band (cameras online, recording servers, the fullest storage, device licences), the recording servers as a table and the cameras by state; what is wrong is shown where it belongs.
- Device groups for cameras, microphones, speakers, metadata, inputs and outputs, with drag and drop.
- The Configuration side is a rail of the areas (Overview, Servers, Rules, Devices, Security, System) with the tree of the chosen area beside it; Security holds Users, Roles and Work schedules, and Warnings on top while a user has one; a state icon on a rail button or a folded row says something inside is down or warns; Alt+1… chooses an area.
- One picker for everything chosen from a list: search, ticks, folders, "All …" standing for its whole kind, and switched-off things hidden until "Show disabled".
- List pages as cards, strips, lanes and tables: user groups, work schedules and reports as cards, users as a directory under their letters, recording servers as strips, failover servers as lanes per group, device groups and cameras as tables that fold open.
- Menus without a title line, with the key that does the same beside an entry.
- The rows in the lists of rules, alarm definitions and XVideo-Wall have the menu of the tree (right mouse button or menu key).
- States, chips and fill bars look the same on every page; a storage that is nearly full says so in words in the table of storages.
- Messages (toasts) at the top right, under the round button, each with the icon of its kind.
- Add hardware with a scan of addresses or a range, or with Express scan, which finds the devices on the network of the recording server by itself; rename, enable, update, move, replace and remove hardware; change its password.
- Camera page with the tabs Info, Settings, Streams, Record, Motion, Events, Client and Privacy, one search and one save bar.
- Live view with 4 to 36 tiles on a page, H.264 and H.265 decoded in the browser, JPEG as fallback.
- Roles as one table with two views: Members (user groups as circles that open into their users) and Areas (the overall security of every role, read in the background and filled in as it comes).
- Roles: create from a template or as a copy, members, overall security, and the effective device permissions of a role in one grid, with where each permission comes from.
- Basic users: create, new password, activate, deactivate, delete; warnings for users in several roles.
- A tour of five short pages for the first person who signs in after the installation, shown once and never again.
- User groups and work schedules: users can sign in to XProtect during their shift only.
- A user group can ask its members for a reason before they play back or export recordings; the reason is written to Activity.
- Reports: roles and users (daily and on demand, PDF and Excel) and camera permissions (PDF and CSV).
- Servers: recording servers with storage, failover, multicast and network settings; failover servers and groups; the mobile server.
- Licence pages and system status.
- XVideo-Wall: when an event comes, chosen users and user groups see cameras or a view in a tab of their Viewing mode, for a time; administrators make the entries and can show one now.
- Rules and events: rules with a wizard (on an event, in a time interval, on a recurring time), shown as a card When, If, Then, Until whose blocks open their step (also on the last step of the wizard); how it stops, with the stop actions of plug-ins; copy, delete, switch on and off. A new rule is switched on unless the last step of the wizard says otherwise; a rule made switched off is never live.
- Alarm definitions: a page in three parts (trigger, when, handling), the same three as steps of a new one, copy and delete.
- Rules and alarm definitions name the items and kinds of plug-ins; what Milestone cannot name says "Unknown …" and why when you point at it, never an id.
- Names that OpenXClient keeps of Milestone's configuration are read again as soon as Milestone announces a configuration change.
- The list of rules shows each rule as a strip (when, if, then, until) with its event, sources and actions by name; the list of alarm definitions is grouped by event group, each with its priority and event.
- User-defined events (new, rename, trigger, delete), time profiles, notification profiles, analytics events and generic events: list, new, change and delete.
- Time profiles: the calendar of a calendar profile (appointments by day, series in words) with add, change and remove of appointments and series.
- Viewing mode: cameras, camera groups, own and shared views and XProtect views in a grid with a layout editor; a view can be linked.
- XProtect views: make, rename, change (layout and cameras) and delete them in the Viewing mode, in your private group (administrators everywhere); a change other than the name makes the view anew in XProtect.
- Tabs in the Viewing mode: every pick opens a tab of its own (Ctrl or Shift on a camera grows the selection in the open tab unless it is pinned); pin, close, close others, close all, drag to reorder, the middle mouse button closes a tab that is not pinned, and a sequence that shows the tabs one after the other every 10, 30 or 60 seconds. The browser keeps the tabs.
- The Viewing tree shows how every camera is by its icon (online, offline, not licensed, disabled or unknown); the tip of its row has the word and the reason of the recording server.
- Archive: recordings of several cameras on one clock with a timeline that has a row per camera (recordings and motion), speeds, reverse, single pictures, previous and next recording.
- PTZ: move, zoom, click to centre, presets and home.
- Snapshot of the shown picture.
- Alarms in the Viewing mode: the list of the alarms you may see with the number of new ones on the switch, a message for a new alarm, the cameras of an alarm live or from the alarm inside its dialog, with a short timeline around the moment of the alarm (the grid stays as it is), and acknowledge, put on hold, close, assign and comment for one alarm or several.
- Export of recordings: mark a span on the timeline in Archive and get the cameras' own video as MP4 or Matroska files, or still images (JPEG) at an interval; up to 16 cameras of the view and 24 hours in one export. Several files come as one ZIP with `export.txt` (cameras, span, who, and the SHA-256 of every file); a video larger than 2 GB is split into parts. The export is kept until it is downloaded, 24 hours at most.
- Smart bar: **Ctrl+K** in both modes (or from the menu of the corner) opens one field that finds cameras, camera groups, views, XProtect views, open alarms, the pages of the Configuration and commands (the other mode, Live or Archive, a time in Archive, the alarms, the Client Settings, the theme, full screen, sign out), and goes there. Recent picks come first; Tab chooses several cameras for one grid. The key is a Client Setting.
- Viewing: the side with the cameras and views folds away when its edge is dragged to the left; a small tab at the left edge of the window brings it back.
- Digital zoom in live view and in Archive: the mouse wheel zooms towards the pointer, up to 8×, a drag moves the picture; Escape or the badge on the picture goes back.
- Stream statistics over the pictures, for every cell: frames per second received and shown, bit rate, resolution, codec, dropped pictures, decoder queue, last GOP, and the recording server, hardware and address of the camera.
- Client Settings, kept in the browser: dark or light theme, camera names always or on hover, pictures in their own shape or filling the pane, recording and motion dots, stream statistics.
- One round button at the top right opens the other mode (Viewing or Configuration), the smart bar, Client Settings (in the Viewing mode), Documentation and Sign out; in the Viewing mode it stands at the end of the row of tabs. Administrators also find Configuration beside Live and Archive.
- Install OpenXClient as an app from Chrome or Edge ("Install as app" in the Client Settings; needs a trusted certificate or localhost).
- The number of cameras recordings are played for at once is a setting (`archiveMaxCells`, 16 by default), and cells beyond it say so.
- Server report for administrators (Connection page): one ZIP with logs, settings, Activity and what Milestone says about itself, without secrets, optionally with names and addresses anonymised.
- Activity says why for every change Milestone refused, not only that it failed.
- Every request has a reference that is in the log, on the calls to Milestone it caused, in Activity and at the end of an error message; the Log page filters by level, user, reference and part.
- Log level and the size and age of the log files are set on the Connection page while the service runs; faults of the page in the browser are written to the log.
- When Milestone stops answering, OpenXClient waits and says "Milestone is not answering, trying again in N s" instead of asking again and again.
- Activity log, service log, and the audit log and system log of Milestone, each with a search, columns to choose and widths to drag; the logs with filters added from a "Filter" menu. In a narrow window each entry's message takes a second line across the table.
- A certificate of your own for the page (PEM or PFX), replaced without a restart.
- Windows installer (MSI) with the service, the firewall rule and HTTPS with a certificate made at the first start.
- The installer uses a data folder that is there already only when nobody but the system can have made or changed it; any other is renamed to `OpenXClient.set-aside-<time>`, and a new one is made.
- An icon of its own: the program, its entry in the list of installed programs and its Start menu entries show the mark of OpenXClient.
- "OpenXClient" on the desktop (of all users) opens the page. `DESKTOPSHORTCUT=0` on the msiexec command line leaves it out; an update keeps that choice.
- The documentation as a website (a start page, a Download page for the installer of the latest release, the Changelog with `CHANGELOG.md` to download, the user guide) and as a copy inside the product ("Documentation" in the menu of the top right corner).

### Upgrading from a pre-release build

A build under the earlier name was never released; whoever ran one from the sources gets these changes with 0.1.0.

- **New names.** The program is `openxclient.exe`, the Windows service `OpenXClient`, the data folder `%ProgramData%\OpenXClient` with `openxclient.db` and `openxclient.log`, the environment variables `OXC_LISTEN` and `OXC_DATA`. `MC_LISTEN` and `MC_DATA` are still read, with a warning in the log.
- **The data comes along by itself.** At a start without anything of its own (no connection, no user group, work schedule or view), OpenXClient copies the database (settings, stored connection, user groups, work schedules, views, Activity), the certificate and the reports from `%ProgramData%\MilestoneCommander`. The old folder is left as it is; delete it when you no longer need it. A copy that fails is taken away again and tried at the next start. The old log, exports, a PFX file and its password are not copied.
- **Only from a folder that is the system's.** The old folder and every file taken from it must belong to SYSTEM, the Administrators or the account of the service, and nobody else may be allowed to write there; a folder that still has the rights Windows gives under `%ProgramData%` (Users may create files) is not taken, and the log says why. Restrict it first (`icacls`), then start the service again.
- **Stop the old service first.** While a Windows service `MilestoneCommander` runs, nothing is taken over and the log says so.
- **A data folder chosen with `--data` or `OXC_DATA`** that holds `commander.db` is taken over where it is: the database is copied to `openxclient.db` beside it.
- **When the stored connection cannot be read** by the account the service runs as now, the log says so and the first setup is asked for again on the computer of the service, with the user groups, work schedules, views and Activity in place.
- **The installer does not replace an installed "Milestone Commander".** It is a product of its own (new upgrade code): uninstall the old one first.
- **The service runs as its own Windows account** (`NT SERVICE\OpenXClient`), no longer as LocalSystem, and the stored password of the service account is sealed for the account that stored it. A password sealed for the whole computer by an early build is read and sealed anew. One sealed for another account (a build run by hand under your own account, then the installed service) cannot be read: the first setup is asked once more, and the log says why.
- **The firewall rule** covers the Domain and Private profiles; `FIREWALLPUBLIC=1` on the msiexec command line adds Public.
- **Installer.** `PORT` and `FIREWALLPUBLIC` given on the command line of an installation or an upgrade win over the remembered values. It needs Windows 10 or Windows Server 2016 or newer, and refuses a `PORT` that is no number from 1 to 65535. To change the port of the installed version, remove it and install it again with `PORT=…`; the data folder stays.
- **A report folder outside the data folder** needs write access for the account of the service: until it has it no report is written, and the Reports page, the log and Activity say so.
- **Everyone signs in once more:** the session cookie is now `__Host-oxc_session`. The browser keeps the theme and the remembered user name; widths and last tabs start anew.
