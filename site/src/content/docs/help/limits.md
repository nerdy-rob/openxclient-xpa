---
title: Limits and settings
description: Every limit of OpenXClient in one place, with the numbers, which of them can be changed and where; and the arguments and environment variables of the service.
---

OpenXClient limits what one person or one page can ask of the service, of Milestone and of the recording
servers, so that one busy page does not starve the others. When a limit is reached the page says so in a
sentence. What OpenXClient does not do at all is on the [feature completeness](../../project/feature-status/) page.

## Signing in and sessions

| | |
| --- | --- |
| Session without **Remember me** | 12 hours from the last use, 24 hours at most |
| Session with **Remember me** | 30 days from the last use, 90 days at most |
| Sessions of one user | 10 |
| Wrong passwords a minute | 5 for one user name from one address, 20 from one address, 100 from everywhere |
| Sign-ins that ask Milestone at once | 4 |
| A sign-in waits for Milestone | 20 seconds |
| A sign-in through an identity provider has to be finished within | 10 minutes |
| Sign-ins through an identity provider begun a minute | 20 from one address, 100 from everywhere |
| User name | 256 characters |
| Administrator rights are asked again | Every 5 minutes of use; without an answer the last one holds for 15 minutes |

## Video

| | At first | Can be set |
| --- | --- | --- |
| Cameras relayed live at once, for everybody | 64 | yes |
| People watching one camera live | 8 | yes |
| Archive sessions at once, for everybody | 8 | yes |
| Archive sessions of one person | 2 | yes |
| Cameras one archive session plays | 16 | yes, 1 to 64 |
| Cameras in a grid picked from the tree | 16 | no |
| Rows of the [smart bar](../../start/smart-bar/) | 50 | no |
| Recent picks of the smart bar, per user and browser | 10 | no |
| Questions to the [assistant](../../start/assistant/) | one open per person, 8 for everybody, 10 a minute; answered one at a time within 5 minutes; 20 steps a plan | no |
| Cells of a view | 64 | no |
| PTZ calls a second per person | 5 | no |
| A PTZ preset | a name of 256 characters, once per camera; a description of 1024 | no |
| A patrolling profile | a name of 256 characters, once per camera; 1 to 50 presets, up to 86,400 seconds at each, 1 to 3,600 seconds for a movement | no |
| A PTZ move without a sign of life from the page | stops after 2 seconds | no |
| A viewer's permission is checked | every 20 seconds | no |

The limits that can be set are read at the start of the service. This release has no page for them; they are
settings in the database of the service, and the defaults suit a system of a few hundred cameras.

## Exports

| | |
| --- | --- |
| Length of one export | 24 hours |
| Cameras in one export | 16 |
| Size of one file | 2 GB; a camera's video that is larger is split into parts |
| Still images in one export | 10,000 |
| Being written at once | 2 for the service, 1 per person |
| Kept per person | 10 |
| Kept | Until it is downloaded, 24 hours at most |
| All exports together | 20 GB at first (can be set, 1 to 10000) |
| Free space that must remain on the disk | 2 GB |

## Towards Milestone

| | |
| --- | --- |
| Requests to the management server at once | 6 for everybody together, at most 4 of them for one person |
| Permission changes (devices, groups, overall security, clearing) | One a second for everybody together; at most 600 of one person waiting |
| After 5 requests without an answer | Nothing is sent for 5, 10, 20, 40, then at most 60 seconds |
| Milestone logs | 31 days in one request, 500 rows a page, 2 requests at a time |
| A log as CSV | 50,000 rows of Activity or of the log (its newest 16 MB), 20,000 of a log of Milestone |
| Status is collected | Only while somebody looked at it in the last 90 seconds |
| Work schedules check Milestone | Every 60 seconds at first (10 to 3600, on the Connection page) |
| A user that OpenXClient deactivated and Milestone no longer lists | Forgotten only after two readings at least 60 seconds apart did not name the user |
| The service stops | Within 25 seconds of being asked. A running export is ended by the stop and has to be started again. |

## Per person and minute

Beyond these the answer is "Too many requests of this kind. Wait a moment":

| | A minute |
| --- | --- |
| Timeline of the archive | 120 |
| Previous and next recording | 60 |
| Refresh of the status | 60 |
| The list of alarms | 20 |
| Activity, the log and Milestone's logs as CSV, together | 6 |
| What changed in the alarms (the page asks every 5 seconds) | 30 |
| One alarm with its history, and the people alarms can be assigned to, together | 60 |
| Changes of alarms (each change counts once, however many alarms) | 30 |
| Triggers of a user-defined event | 30 |
| Look-aheads of the rule wizard (each step asks Milestone what comes next) | 120 |
| Lists of the pickers of rules and alarm definitions | 120 |
| Choices of the event of an alarm definition | 120 |
| New, changed, made anew and copied rules, together | 30 |
| New, changed and copied alarm definitions, together | 30 |
| Alarm definitions opened | 60 |
| The list of rules, and the list of alarm definitions | 60 each |
| The overall security of all roles (the page asks every 3 seconds while it fills) | 240 |
| Appointments and series of a time profile: added, changed, removed | 30 |
| XProtect views: new, saved, deleted | 30 |
| PTZ presets: read | 120 |
| PTZ presets: new, changed, made the default, deleted | 60 |
| Patrolling profiles: read | 120 |
| Patrolling profiles: new, changed, deleted | 60 |
| Patrolling started or stopped | 30 |
| XVideo-Wall entries: new, changed, deleted, shown now | 30 |

Reading everything again from Milestone (F5 on the tree) is taken 30 times a minute per person. Beyond that the
service answers with what it read last, without an error.

## In one request

More than this is refused, not cut:

| | |
| --- | --- |
| Members or devices in one change | 500 |
| Cameras in one request | 64 |
| Addresses in one scan of a range | 254 |
| Logins tried by a scan | 3 |
| Name of a thing | 256 characters; a device group 200; a view 80 |
| Devices in a device group | A warning from 400 (Milestone's advice) |
| Alarms changed at once | 100 |
| Alarms in the list | The newest 1000 of a state |
| Comment on an alarm | 1000 characters |
| XVideo-Wall | 200 entries; in one entry 64 sources, 500 users and user groups, 16 cameras; 8 open pages of one user follow it |
| Reason before recordings are opened or exported | 500 characters, one line; more is cut |

## Rules and events

| | |
| --- | --- |
| Exceptions of one occurrence of a series in a time profile | Set in Management Client |
| A change of an appointment or series of a time profile | Removes it and adds it anew |
| A series of a time profile | Every 1 to 999 days, weeks, months or years; until a day, after 1 to 999 times, or without end; each time lasts less than a day |
| An appointment of a time profile | Lasts at most a year; a subject of at most 256 characters |
| Instructions of an alarm definition | Set in Management Client |
| Data sources of generic events | Set in Management Client |
| Settings of a plug-in's action that name items of the plug-in | Every item of every plug-in is offered (Milestone does not say which kind the action wants); a rule that has them keeps them when it is copied or another part is changed |
| Events of a plug-in that Milestone does not list | Shown as "Unknown event"; a rule with one is changed here only by choosing another event |
| An action with devices added to a rule that does not have it | Milestone does not take it: the rule is made anew, with a new id |
| A new user-defined event | Can be triggered only once Milestone's event service knows it (measured: one was still unknown after more than an hour) |
| Name of a rule, an alarm definition or an event | 256 characters |

## Storages and archives

| | |
| --- | --- |
| Retention time of an archive | Longer than that of the storage or archive before it, shorter than that of the next one |
| Archives that can be deleted | The last one of a storage |
| Schedule of an archive | Once a day, or every 1 to 23 hours between two times of the day; weekly and monthly ones are set in Management Client |
| Path of an archive | Chosen when it is added, not changed afterwards |
| Frame rate of an archive | 0.00028 to 100 pictures a second |

## Kept for how long

| | |
| --- | --- |
| Log files | 30 days and 500 MB together at first; a new file after 20 MB and with every day (Connection page) |
| Detailed logging | Switches itself off after an hour |
| Activity | Until it reaches 100 MB; then the oldest tenth goes |
| Reports | kept 365 days at first (1 to 365, Reports page); up to 20 schedules |
| Exports | Until they are downloaded, 24 hours at most |
| A server report waiting for its download | 10 minutes; at most 200 MB |
| The previous certificate (`.bak`) | 30 days |
| The self-signed certificate | Valid 820 days, renewed 30 days before its end |

## Arguments and environment

The installed service needs none of these: the installer sets them. They are for running `openxclient.exe` by
hand.

| Argument | Environment | |
| --- | --- | --- |
| `--listen <address:port>` | `OXC_LISTEN` | Where the page is served. `127.0.0.1:5290` at first; the installed service uses `0.0.0.0:<port>`. |
| `--data <folder>` | `OXC_DATA` | The data folder. `%ProgramData%\OpenXClient` at first. |
| `--http` | | Serve without encryption. For development only. |
| `--reset-connection` | | Forget the stored service account, then start: the first setup is asked again. See [Troubleshooting](../troubleshooting/#the-service-account-no-longer-works). |
| `--service` | | Run under the Windows service manager. Set by the installer. |
| `--help` | | Print these |

The installer has properties of its own: `PORT`, `FIREWALLPUBLIC`, `DESKTOPSHORTCUT`, `INSTALLFOLDER`; see
[Installation](../../start/installation/#options-on-the-command-line).
