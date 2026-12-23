---
title: Reports
description: The reports of OpenXClient. Every role with its users as PDF and Excel, which role may do what on which camera, and the camera report, on schedules or at once.
---

**System > OpenXClient > Reports** writes its reports on schedules or at once. The page and the reports are for
members of the Administrators role only. It has the cards **Scheduled reports**, **Folder**, **Camera
permissions** and **Health reports**, and below them the reports written.

![The Reports page](../../../assets/screens/reports.png)

## Roles and users

Every role with its users, as a **PDF** and an **Excel** file.

- A summary: roles, users in roles, activated, disabled, off shift.
- Per role: its users with **Activated**, **Disabled** or **Off shift**, and whether the role is switched on
  for the Smart Client, the Web Client and the mobile client.
- The Excel file has the sheets Roles, Summary and Changes.

**Run now** writes it at once.

## Scheduled reports

The card **Scheduled reports** lists the schedules, each with when it writes next and a switch. At first there is
one: roles and users every day at 06:00. **Add** schedules another; a press on a row, or **Change…** in its menu,
changes it; **Delete schedule…** stops it (the reports it wrote stay).

| | |
| --- | --- |
| **Report** | Roles and users, Camera permissions, Camera permissions with disabled cameras, the Camera report, or one of the health reports below |
| **Every** | Day, Week (on a day of the week) or Month (on day 1 to 28, which every month has) |
| **At** | The time of day, by the clock of the computer of the service |

Up to 20 schedules. **Keep reports for** (1 to 365 days, 365 at first) holds for every report; older ones are
deleted. All go into the one folder below. A report that could not be written is tried again every ten minutes
and noted in Activity once a day. A day the service was not running is not made up for, but a weekly or monthly
report is written when the service runs again within the week.

The [assistant](../../start/assistant/) schedules one too ("every Monday at 7 save the camera report to
D:\Reports"); its plan shows the report, how often, the time and the folder before **Run**.

### The folder

At first the reports go to `reports` in the [data folder](../../start/installation/#the-data-folder-backup-and-move).
**Choose** opens a list of the drives and folders of the computer of the service; **Standard folder** goes back.

- The folder must be on a **drive of that computer**. A network share, a mapped network drive or a device path
  is refused.
- The account of the service, `NT SERVICE\OpenXClient`, must be allowed to write there.
- The service tries the folder at its start and every hour. When it cannot write there, the card **Folder** says
  so and Activity gets an entry "Report folder" once a day.

## Camera permissions

Which role may do what on which camera, as a **PDF** and a **CSV** file: one row per role and camera with the
effective permissions, as the [role editor](../roles/#devices) shows them. Tick **Include disabled cameras** if
you want them, then **Write now**. The report is written in the background, with a bar; **Cancel** stops it.

On a large system this takes a while: one question to Milestone per role.

## Camera report

Every camera as the system status knows it, as a **CSV** file: state, recording, recording server, hardware,
model, address, resolution, frame rate, codec, bit rate and the size of its recordings. Written by a schedule, with
every camera the service sees; the assistant downloads the same file of the cameras you may see ("give me the
camera report").

The same cameras are a page too: **Devices › Camera report**, one table that sorts by any column (camera, state,
recording server, hardware, resolution, fps, bit rate, storage used, recording, downtime), with a state filter
(All, Problems, Offline, Was down, Not recording now, Recording off), a search, and **CSV** for the file above. The
downtime column counts the last day, week or 30 days; its tip says how often the camera was down and the longest
time. A press on a row opens the camera. The page reads again every 30 seconds.

## Camera downtime

The service notes when a camera goes down (offline, or its recording server does not answer) and when it comes back.
It looks once a minute, also while nobody has OpenXClient open, and keeps 90 days. Milestone is only asked the
status of the cameras for it; nothing is written there. While the service is stopped or cannot reach Milestone it
sees nothing: an outage that was open then ends where the service last saw the cameras, marked as such. The first
time the page shows downtime it says since when the service has followed it.

## Health reports

CSV files of what the service sees, each with the mark that makes Excel read it as UTF-8. Choose one in the card
**Health reports** and press **Write now**, or schedule it.

| Report | One row per |
| --- | --- |
| **Storage report** | recording storage and archive: recording server, path, available, used and free GB, how full, state (OK, Nearly full from 90 %, Full from 95 %, Not available), size and how many days it keeps |
| **Recording servers** | recording server: host, version, enabled, connected or why not, cameras online and offline, Mbit/s, storages |
| **Disabled devices** | hardware, camera, microphone, speaker, metadata device, input or output that is switched off, with its hardware and recording server |
| **Device counts** | recording server, and one row All: hardware, cameras, online, offline, not licensed, recording now, recording switched off, and the devices of the other kinds |
| **Open alarms** | open alarm, newest first, at most 1000: number, name, time, priority, state, source, assigned to, message |
| **Retention check** | enabled camera: how many days its storage and archives keep, its oldest and newest recording, how many days it holds now, and a state: OK, Shorter than set (a day less than set, or than the camera's age), Nothing in 24 hours, No recordings, Recording switched off, Not asked (with why) |
| **Security check** | hardware, those with findings first: address, HTTPS, model, firmware, when its password was changed and how many days ago, and the findings: reached over HTTP, password not changed for over a year, firmware or password date not known |
| **Models and firmware** | maker, model and firmware: how many hardware and cameras, how many firmware versions the model has here, and the names of the hardware (the maker is the first word of the model) |
| **Naming check** | camera, those that do not fit or share a name first: whether its name fits the pattern **Camera names like** (`*` any text, `#` a digit, `?` one character, capitals or not; for example `CAM-###-*`), and whether another camera has the same name |
| **Camera downtime** | outage of the last 30 days, oldest first: camera, recording server, down from, back at, minutes down, why, and a note when it still lasts or when the service did not see its end |
| **Camera clocks** | enabled camera, those off by more than 5 seconds first: how far the time of its pictures lay from the clock of the computer of the service when it was last watched live. Cameras nobody watched since the service started are listed as such |

## The list

The reports stand under the day they were written ("Today", "Yesterday", then the weekday and date), each with
its time and its files: **PDF**, **Excel** or **CSV** downloads it. **Delete report…** in the menu of a row, or
**Del**, deletes a report after a question; its files are deleted from the folder.

## Not built

- Milestone's own configuration report.
- Sending reports by e-mail.
