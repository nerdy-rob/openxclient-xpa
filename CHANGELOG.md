# Changelog

Notable changes to OpenXClient, newest first. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
versions: [Semantic Versioning](https://semver.org/). New changes go under **Unreleased**; a release renames that
section to its version and date, and the release workflow copies it into the GitHub release. Each entry is one
short line in plain words, `- **<Short name>**: <what the user can do now>.`; limits are left to the docs.

## [Unreleased]

### Added

- **XRules**: Build your own rules from events, HTTP requests in and out, Modbus, time, logic and actions on a canvas, with data points you can show on maps and dashboards; XVideo-Wall entries are rules now. See the docs for the limits.
- **Jump to bookmarks**: The jump buttons beside Play in the Archive can go to the next or previous bookmark of the camera or of the whole view.

### Changed

- **Assistant counts right**: The assistant gets cameras by codec, alarms and the retention time of storages counted in advance, so small models get them right too, and the card that disables a device says that it is not deleted.
- **Choosing an event**: Where a rule, an alarm definition or an XRules node chooses its event, the event groups are in alphabetical order and groups without events are no longer listed.

## [1.5.0] - 2026-12-27

### Added

- **Object Tools**: Search recordings for people, cars and other objects and watch live cameras for them in an area, across a line or by number, with a model you upload that runs in your browser; see the docs for the limits.
- **XProtect format**: Recordings can be exported in Milestone's own format, signed and with a password, with the Smart Client Player; see the docs for the limits.
- **Maps without a tile server**: Upload a map file (MBTiles) under Tile Servers and OpenXClient draws geographic maps from it, with no way to the internet; see the docs for the limits.
- **Rule log**: Read what your rules wrote into Milestone's rule log under System > Milestone, like the audit log and the system log.
- **Levels as icons**: The logs show the level of a line as a coloured icon instead of a word.
- **Names in a log entry**: The rule wizard puts the device name, event name, triggering time or rule name into the text of a log entry.

### Changed

- **Devices under their hardware**: In the tree a hardware shows its cameras and its other devices in use, and everything disabled in one row that opens on a press.
- **Role permissions easier to read**: The device permissions of a role are a tighter grid that marks the row and column under the pointer, and the overall security shows what is set first, with the rest of a large area behind one button.
- **Record tab clearer**: Each setting has its switch in front of its sentence, and the settings are dimmed while Recording is off.
- **Quieter Cameras page**: A hardware whose cameras all work shows only a tick, so the ones with a problem stand out.
- **Windows accounts into a role**: Add a Windows account straight to a role, from the tree or the Members dialog of the role, without a user group, and choose it from a list of the accounts of the computer and its domain.
- **General page**: The Connection page is called General, has two columns with wider fields, a Save button only where something was changed, and the settings of the statistics.
- **Device pages fuller**: On the page of a camera the settings of motion detection show while it is on and the tab Settings is called Streams, and what is only read about a camera or a hardware stands under its picture on every tab.
- **One look for settings**: Rows and fields of settings have the same height and widths on every page.
- **Forms as cards**: The pages of an identity provider, a rule, a time or notification profile, an event, an alarm definition and a role show their settings as cards in two columns instead of rows as wide as the page.

### Fixed

- **Download of an export**: The Download button stays readable under the pointer and shows that it is working.

## [1.4.0] - 2026-12-25

### Added

- **Time-lapse**: Make a video of one camera with a picture every so often over up to 31 days, watch it in the page and download it; see the docs for the limits.
- **Statistics rows**: A row of several cameras names each with its value in a tooltip at the pointer, every line has a colour of its own, and cameras are chosen by the folders of their device groups, all as one line or a line each.
- **Go to hardware**: The menu of a camera, microphone, speaker, metadata device, input or output opens the hardware it is on.
- **Devices of a hardware**: The menu of a hardware lists all its devices to jump to one, and its page shows pictures of enabled cameras only.
- **Recorded metadata follows**: The list of recorded metadata shows new packets by itself while it stands at the newest.
- **Boxes in search results**: What fits a metadata search is boxed on the pictures, and the pointer on a box shows it enlarged at the size it was recorded; see the docs for the limits.

### Changed

- **Info of devices and servers**: The Info tab of a hardware, a camera, the other devices and the servers shows what is only read in two columns, and the Id is copied with a button instead of shown.
- **Failover server on one page**: The settings of a failover server are three cards on one page instead of three tabs.

### Fixed

- **Answers of the assistant**: It is told when a camera, group, view, dashboard or map it wants to open is not there, when a name belongs to another kind of thing, when licences are missing or in a grace period, and the names of the “All cameras” groups in rules.
- **Storages in order**: The Overview and the list of recording servers show every storage, each recording storage followed by its archives.

## [1.3.0] - 2026-12-24

### Added

- **Add with a check**: An RTSP source or an ONVIF device is checked before it is added, and set up after; see the docs for the limits.
- **Alarm views**: Work through open alarms on a wall of pictures and accept, hold, give back and clear them there; see the docs for the limits.
- **Alarm follow-up**: An alarm can be opened in the Archive at its time, and closed with a step to the next new one.
- **Reports**: The Reports page writes a device inventory and a recordings report as PDF and Excel, lists the reports in one list by kind, and deletes one or all of them; see the docs for the limits.
- **Smart bar**: It also finds rules, alarm definitions and maps, starts a new basic user, role or rule, and triggers a user-defined event.
- **Globe**: A geographic map can be shown as a globe in the Viewing mode.

### Changed

- **Statistics**: One page where you choose the data, among them the outages, used space and recording span of each camera; the time is chosen by zooming.
- **Record tab**: The recording settings of a device are a few plain sentences with the storage as the last line; see the docs for what is no longer offered.
- **Tree of the Viewing mode**: The views come first, then the cameras, then dashboards, alarm views and maps under Visuals.
- **Small changes**: An offline camera keeps the shape of a picture, the events a camera offers are grouped by topic, and the menu of a recording server is shorter.

### Fixed

- **Camera lists**: Sorting orders all cameras, not only the page shown, and the list beside a recording server no longer scrolls sideways.
- **Mobile server over http**: A mobile server that answers over http only is read, with a warning, and its users are shown by name.
- **Maps moved quickly**: A map that is moved and zoomed without a rest no longer stops with “Too many requests”.

## [1.2.1] - 2026-12-23

### Added

- **Logs of a certain day**: The audit, system and event log of Milestone take a time range from one moment to another.

## [1.2.0] - 2026-12-23

### Added

- **AI assistant**: Ask the smart bar about the system in your own words, with a model of your choice (Claude, an OpenAI-compatible service or a local model), and let it propose changes that you accept; see the docs for the limits.
- **Zoom by rectangle**: Drag a rectangle over a picture to zoom to it.
- **Smart Map and hotspot cells**: A view's Smart Map cell shows its cameras on a map, a hotspot cell shows the camera last clicked in the view or on that map, and a right click makes a cell a hotspot.
- **Maps in views**: A map of OpenXClient can be dragged into a cell of a view, as a dashboard can.

## [1.1.0] - 2026-12-22

### Added

- **Who is connected**: The Overview shows administrators who uses the Smart Client or the Management Client now, see the docs for the limits.
- **Open as archive tab**: The large live picture of a camera opens its recordings too, beside the live tab.
- **Dark map**: The wizard of a new tile server offers OpenFreeMap, dark or as streets, free and without a key.
- **CAD floor plans**: A floor plan can be a DXF drawing, sharp at every zoom, with layers to turn on and off and a scale, see the docs for the limits.
- **Used space of a camera**: The table of cameras in Statistics shows how much room the recordings of each camera take.

### Changed

- **Cameras of a recording server**: Its page no longer shows disabled cameras, neither live nor in the list.
- **More live streams**: Up to 512 live streams and 64 people a stream by default, see the docs for the limits.
- **Exports after download**: A downloaded export stays 10 minutes and can be downloaded again.
- **Reset from the command line**: `--reset-connection` and `--reset-port` end after the reset; start the service afterwards.
- **Stopping tasks**: Only tasks known to stop cleanly can be stopped from the panel.

### Fixed

- **Vector maps close up**: A map with a vector style no longer goes blank when zoomed in to buildings.
- **Firewall rule after a failed upgrade**: An upgrade that fails leaves the version before with its firewall rule.
- **The service's own login**: It can no longer be deleted, given a new password or taken out of Administrators from the page.
- **Large and slow systems**: Searches cover everything before a list is cut, slow recording servers get more time, long lists from Milestone are read whole, and the page loads and searches faster.
- **Recordings that answer slowly**: A long group of recordings is waited for in the archive and in an export; a cell that fails tries again with growing pauses.
- **Questions before large changes**: Disabling several devices, lowering the statistics size below what is in use, ticking a whole permission column and closing a wizard with changes ask first.
- **Saving a role**: Only what was changed is written, and Activity names it.
- **Service start**: The service counts as started once the page is served, restarts background work that stopped, and keeps its port for itself.
- **Smaller fixes**: Failover Set acts on the devices shown, a dashboard renamed while edited can be saved, alarms that fail no longer hold up the rest, and views of recordings end for a former administrator who lost a camera.

## [1.0.0] - 2026-12-21

### Changed

- **First stable version**: The same program as 0.11.0, from here on with stable version numbers.

## [0.11.0] - 2026-12-20

### Added

- **Hide offline cameras**: A Client Setting keeps offline cameras out of the tree in Live; they appear by themselves when they come online.

## [0.10.0] - 2026-12-20

### Added

- **Metadata search**: Find people, vehicles and faces that your cameras recognised, also by clothing, age, licence plate and more, as bars on the timeline of the Archive, with bounding boxes on the pictures when you switch them on; see the docs for the limits.
- **Recorded metadata**: The page of a metadata device shows what it recorded, packet by packet with its XML; see the docs for the limits.

### Changed

- **Devices under Servers**: In the bar on the left of the Configuration, Devices comes right after Servers.
- **Jumps and speed in the Archive**: One button on each side of Play jumps back or on by what you choose, from one picture to a day, and the speed is an arc round Play.
- **Selected camera in the Archive**: The rows of the others in the timeline are dimmed, and a second press on the picture takes the selection away.
- **Date in the Archive**: A press on the time in the middle of the timeline opens a calendar.

### Fixed

- **Privacy masks**: Cameras whose mask leaves whole rows of the picture free are shown again, with their mask.
- **Retrieve from camera**: A camera that is offline no longer keeps you from retrieving from the others shown.
- **View cones on geographic maps**: The dots of a cone show only when you are near enough to use them.
- **Lock evidence**: The cameras are a list with one a line, as in an export.
- **Archive buttons**: The Export button is no longer cut off at some window widths, and the time of the timeline is in the middle of the pictures.

## [0.9.0] - 2026-12-20

### Added

- **Delete a recording server**: Its menu deletes a recording server with all its hardware, after you type its name.
- **Presets from the camera**: The presets stored in a PTZ camera can be taken over; not yet tried with a real camera.
- **Stop a task**: A task Milestone is working on can be stopped from the list of current tasks.
- **Add hardware from the smart bar**: The smart bar opens the Add hardware wizard of each recording server.
- **Permissions of a device group**: The menu of a device group opens a role right where its permissions on that group are set.
- **Permissions on items**: A role's permissions on single Smart Walls, view groups, events and plug-in items can be set; see the docs for the limits.
- **Search bookmarks**: The Archive lists and searches the bookmarks of the cameras shown and goes to the one you press.
- **Move and encrypt storages**: A storage or an archive can be moved to another folder, and a storage can be encrypted; see the docs for the limits.

### Changed

- **Storage of a camera**: The switch to move earlier recordings is gone, as Milestone ignores it; they stay in the old storage.
- **Views stay current**: Views and folders changed in Smart Client show in Viewing by themselves, or at once with "Sync views" in the smart bar.
- **Geographic maps and Smart Map**: View cones of cameras, positions of microphones, speakers, inputs and outputs, and saved positions (locations) are the same in both products; see the docs for what is shared.
- **Large maps**: A map holds up to 5000 cameras and stays quick with many of them; see the docs for the limits.
- **Device permissions of a role**: The list shows once it is complete, with the progress until then.

### Fixed

- **Smart bar**: Its key opens it again at once after it was closed; now and then a press did nothing.

## [0.8.0] - 2026-12-19

### Added

- **Sound**: You can listen to the microphone of a camera, live and with its recordings, and export it with the video; see the docs for the limits.
- **Camera positions on geographic maps**: Cameras stand where Milestone's Smart Map has them, and positions you set are saved there too.

### Fixed

- **Alarm list**: Without open alarms the list says so instead of loading for ever.
- **Express detection**: A search the recording server breaks off is started once more by itself.

## [0.7.0] - 2026-12-19

### Added

- **Maps**: Floor plans and geographic maps with cameras and other items, shared with roles and opened in Viewing.
- **New version notice**: Administrators see when a new version is out.
- **Terms of use**: The terms are shown once, before the first setup or after the update.
- **Port in the settings**: Administrators can change the port of the page under Connection.

### Fixed

- **Retrieve from camera**: Recordings are no longer requested from a camera that is offline.

## [0.6.0] - 2026-12-18

### Added

- **Privacy masks**: Cameras with a privacy mask are shown with the mask painted over the picture; who may lift masks can lift the liftable ones.
- **Lift approved by another user**: Who may not lift a privacy mask can have another user who may approve the lift with their login.
- **Recordings from the camera**: Recordings of a span can be fetched from the cameras' own storage in the Archive, from several cameras at once.
- **Mobile users**: The Overview lists who uses the mobile app now with their bandwidth, and the mobile server has a Status tab.

### Fixed

- **Recorded bit rate**: Recorded counts only the cameras that are recording now, so it no longer equals Incoming.
- **Camera picture**: The picture of a camera page has the same size on every tab, and the grids of Motion and Privacy move with the live picture.

### Changed

- **Device permissions of a role**: The devices the role has permissions on come first, set apart by a line.
- **Camera list of a recording server**: Online shows the figures without state, Problems only the state and why.
- **Archive controls**: Add a bookmark stands first, Latest and Export are icons, and the switch has even room on both sides.
- **Viewing cameras**: Cameras of switched-off hardware are no longer listed in the Viewing mode.
- **Light theme**: The space beside a picture is a quiet grey instead of black, and the menu buttons no longer look switched off.
- **Current tasks**: A task started here names its camera and span.

## [0.5.1] - 2026-12-18

### Fixed

- **Service stop**: The service stops within its time again, so an upgrade no longer hangs on "stopping" and needs the process ended by hand.

## [0.5.0] - 2026-12-18

### Added

- **Area pages**: Each area of the Configuration has a page of figures and cards, and the Overview has the rail alone beside it.
- **Dashboards**: Administrators make dashboards of buttons, a clock, alarms, states, inputs and outputs and pictures, and share them with roles; they open in a tab or in a cell of a view.
- **Statistics**: How Milestone, the recording servers, the cameras and the service behaved is kept over time and shown as charts; see the docs for the limits.
- **Bookmarks**: Bookmarks can be seen, added, changed and deleted on the timeline of the Archive.
- **Evidence locks**: Evidence locks can be seen, set and lifted on the timeline of the Archive, and the locks of the cameras played are listed.
- **Folders of views**: Folders of views can be made, renamed and deleted, and a view can be moved to another folder.
- **Rules grouped**: The list of rules can be grouped by several categories.
- **Rules export and import**: Rules can be exported to a file and imported again, also on another system; see the docs for the limits.
- **Several rules deleted**: Rules chosen together in the tree can be deleted after one question.
- **More rule actions**: Rules can put cameras or a text on a video wall, start archiving and send video to a Matrix recipient.
- **Licence and system**: The licence and the management server are one page, where the site's name can be changed.
- **Licence activation**: Administrators can activate the licence online or with files, change the licence file and stop automatic activation.
- **Event log**: Administrators can read, search, filter and download Milestone's event log.
- **Tasks**: A round button beside the corner shows the tasks Milestone is working on.
- **Failover at a glance**: A failover server that stands in for a recording server is shown at work, and the Overview shows the failover and mobile servers.
- **Sorting**: Tables of lists sort by a press on a column head.
- **Screenshots on the website**: The start page shows the screenshots in a carousel that can be swiped and opened full screen.
- **Back and Forward**: The browser's Back and Forward go through the pages of the Configuration and in and out of the Viewing mode.

### Changed

- **Alarms**: The alarms slide up over the cameras from a strip at the foot of the side, or with Alt+A.
- **Views**: The views of XProtect are the only views; OpenXClient's own views are gone.
- **Timeline colours**: The Archive timeline shows recordings in blue and motion in red.
- **24-hour clock**: Times are always written on a 24-hour clock.
- **Export dialog**: The span comes first and the marks can be cleared.

### Fixed

- **Bit rates**: Bit rates are no longer eight times too high.
- **Zoomed live pictures**: A zoomed live picture gets the camera's largest stream.
- **Failover and recording servers**: A failover server in standby, and a busy recording server, are no longer shown as not answering, and a server whose name does not resolve is reached without a wait.
- **XVideo-Wall and views**: An entry keeps showing its view after the view was changed or moved.
- **Fixes**: Smaller fixes in the Milestone logs, private groups of views and servers without an address.

## [0.4.0] - 2026-12-17

### Added

- The smart bar changes each Viewing setting of the Client Settings at once: stream statistics, recording and motion dots, camera name, picture, adaptive streaming and the sound of a new alarm.
- Client Setting **Adaptive streaming**, on by default: a live cell is sent the camera's smallest live stream that is large enough for it.
- The documentation has a page on how long a live picture takes from the camera to the screen, as measured.

### Changed

- A live cell asks for its stream by its real size on the screen and the shape of the camera's picture, upright cameras too, not one small size for every cell in a grid; the camera tiles of the Configuration and the alarm dialog as well.
- The feature completeness page is one table that can be searched, filtered by status, plan, effort and client, grouped and sorted; the address keeps the choice, so a view can be shared.

## [0.3.0] - 2026-12-17

### Added

- Alarm statistics in the Viewing mode: the chart icon beside the search of the alarms opens a tab with the alarms of a time range by time, camera, priority and state. A press on a bar lists its alarms; everything is saved as PDF or CSV.
- **Acknowledge all** and **Close all…** above the list of alarms, for everything that is listed.
- The settings of several cameras at once: choose them in the tree, or take a hardware, a device group or a recording server, and **Settings of N cameras…** in the menu. Where they differ it says so and shows who has what; only what you change is saved, and a camera that did not take it is named with the reason.
- The warning on a user in several roles can be dismissed, for one user, the chosen ones or all; it comes back only when the user gets another role.
- Playback of one camera in Live: a button beside the snapshot button plays its recordings in its own cell with a small timeline, while the other cameras stay live.
- Time limits for playback of a role: the clock beside **Playback** in the role editor sets a time profile and “only the last” minutes, hours or days, on a device or a device group. Archive and export keep to them.
- Video in AV1: live, recordings and export as MP4 or Matroska, as the camera sends it.

### Changed

- The search of the tree is emptied when something is opened or another area or mode is chosen, in both modes, so that the whole tree is there again.
- Settings of cameras, hardware, devices, recording, failover and mobile servers and the Connection page are cards side by side instead of long lists; what a switch turns off is hidden.
- The settings of a camera are a table with a column per video stream in use; a press on a value changes it, and of several streams only what differs is shown at first.
- What a stream is used for (live, recording, defaults, gaps filled from the camera) stands on the stream; the tab Streams is gone. Streams are added and removed with Save, and combinations Milestone refuses are not offered.
- Recordings are played, looked up and exported with the login of the signed-in user, so that the recording server itself refuses what they may not play.
- One person may have four views of recordings open (two before), everybody together 16 (eight before).

### Fixed

- More than 100 alarms can be acknowledged, closed, assigned and changed at once.
- The column filter of the Roles page no longer goes on filtering after the page was left and opened again with an empty field.
- A live picture that fell back to JPEG because the browser cannot play the camera's codec goes back to video by itself when the camera is set to a codec it can play.
- XVideo-Wall: cameras of an entry with “Into cell” are all shown, also when the grid that shows has fewer cells.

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
