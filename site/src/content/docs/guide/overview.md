---
title: Overview and system status
description: The first page of OpenXClient's Configuration, with four figures (cameras, recording servers, storage, licences), the recording servers and the cameras by state; and the tree.
---

**Overview** is the first page of the Configuration and the first button of the rail. It shows the state of the
system at a glance.

![The Overview: four figures, the recording servers and the cameras by state](../../../assets/screens/overview-dark.png)

The figures are collected only while somebody has the page open, and the page keeps itself current; the line
at the top names the management server and its version and says with "Updated …" how fresh the figures are.
There is no refresh button anywhere: **F5** on the tree reads everything again from Milestone.

The page keeps one width on a wide screen and rearranges itself in a narrow window. There is no separate list
of problems: what is wrong is shown where it belongs, with an icon and in words, never by colour alone.

## The four figures

One band of four figures, each built the same way: a number, a thin bar and one line that says how things are.
Each one can be pressed.

| | | |
| --- | --- | --- |
| **Cameras online** | Of the cameras that are enabled, how many are online; the line counts the offline, not licensed and disabled ones. | Opens the list of cameras below. |
| **Recording servers** | How many are connected; the line says how many are not, or the bit rate of the video that comes in. | Opens [Recording servers](../servers/). |
| **Storage** | How full the fullest storage is, with its free space and the number of storages; a storage that is not available is said here. | Opens its recording server. |
| **Device licences** | How many are in use and free, and whether all are activated, in a grace period or without a licence. | Opens [License information](../licences/). |

A storage is marked as a warning from 90 % full and as critical from 95 %.

## Recording servers

A table with one row per recording server: **Connected**, **Not connected** or **Disabled**, how many of its
cameras are online and offline, its bit rate, its storage and its version. The storage shown is every storage
of the server that is not available or nearly full, else its fullest one, with its name, how long it keeps
recordings, how full it is and a bar. Under a server that is not connected stands the reason. Press a row to
open the server. In a narrow window the bit rate and the version are left out.

## Cameras

A bar and one entry per state: **Online**, **Offline**, **Not licensed**, **Disabled** and, when there are any,
**Unknown**. Press a state to get the list of those cameras below, with the columns Camera, State, Why,
Recording server, Resolution, Bitrate and Recording, a search (the icon at the end of the row) and the filters All / Online / Offline / Not
licensed / Disabled.

## Alarms

For everybody whom Milestone lets see alarms, read with their own login: how many open alarms are **New**,
**In progress** and **On hold** (each opens the alarm list of the Viewing mode with that filter), the open ones by
priority as a bar, how many were raised in the last day and in the last week (open and closed), and since when the
oldest new alarm waits. The figures are read at most every 30 seconds. When more than 1000 alarms of a state exist, a
figure says "1000+".

## Users and roles, work schedules

For administrators only: how many users, roles and [user groups](../user-groups/) there are and whether users
have a [warning](../users/#warnings); how many [work schedules](../work-schedules/) there are, who is on shift
now, who is deactivated by a schedule, and when the next change comes. Each row leads to its page.

## The rail and the tree

The left side of the Configuration is a narrow rail of the areas and, beside it, the tree of the area you chose.
**Overview** on the rail opens this page and leaves the tree of the last area beside it.

| Area | Its tree |
| --- | --- |
| **Overview** | This page |
| **Servers** | **Recording servers** (each with its hardware, and below a hardware its cameras), **Failover servers**, **Mobile servers**. See [Servers](../servers/). |
| **Rules** | **Rules and events**: Rules, Time profiles, Notification profiles, the folder **Events** (user-defined, analytics and generic events), Alarm definitions and, for administrators, XVideo-Wall. See [Rules and events](../rules-events/) and [XVideo-Wall](../video-wall/). |
| **Devices** | Milestone's device groups: Cameras, Microphones, Speakers, Metadata, Inputs, Outputs. See [Devices](../devices/). |
| **Security** | **Warnings** (users with a warning, only while there are any), **Users** (Basic users, Windows users and, for administrators, Not in any group and User groups; see [Users](../users/)), **Roles** (every role with its members; see [Roles](../roles/)) and, for administrators, **Work schedules** (see [Work schedules](../work-schedules/)). |
| **System** | **OpenXClient** (administrators only): Reports, Activity, Log, Connection. **Milestone**: Audit log, System log, License information. |

You see the areas you have. **Alt** + **1** to the number of areas chooses one by its place (**1** is the Overview).
With the keyboard, **Tab** reaches the rail, the arrow keys, **Home** and **End** move in it, **Enter** or
**Space** chooses, and **→** goes into the tree (**←** on a top row of the tree comes back).

Icons carry the state of servers, hardware and cameras: online, offline, not licensed, disabled. When something
inside an area is down or warns, its rail button carries a state icon (red for down, orange for a warning), and
so does a folded row whose branch holds it; point at it to read what. Rows carry no numbers.

The search at the foot of the tree looks through every area, with the hits under the name of their area.

### Using the tree

It behaves like a list in Windows:

| | |
| --- | --- |
| Press a row | Choose it and open its page |
| **Ctrl** + press, **Shift** + press | Choose several users, cameras, hardware or device groups; **Esc** lets go of them |
| Right mouse button, menu key, **Shift+F10** | The menu of the row, or of all chosen rows together |
| Arrow keys, **Enter**, **Space** | Move, fold, open |
| **F2** | Rename a hardware, a camera or a device group |
| **Del** | Take users out of the group or role they are shown under, devices out of their group; remove hardware or delete groups, after a question |
| **F5** | Read everything again from Milestone |
| **Ctrl+F** | The search at the foot of the tree, which looks through every area |
| **Ctrl+K** | The [smart bar](../../start/smart-bar/): a page, a camera or a view by its name, in both modes |
| Drag | Users onto a user group or a role; cameras, devices or a hardware onto a device group; users and user groups onto the days of a work schedule. Dragging one of several chosen rows takes all of its kind. |

The page you had open is opened again after a reload of the browser.

## What you see depends on your role

The tree and the Overview come from what the service account reads, cut down to what you may read in Milestone.
Members of the Administrators role see everything. See [Signing in](../../start/signing-in/#what-you-may-do).

## What it needs

The service asks every recording server directly. It needs a network path to each of them on its port (7563
unless changed). A server the service cannot reach shows as **Not connected**; see
[Troubleshooting](../../help/troubleshooting/#a-recording-server-shows-not-connected).

## Not built

- CPU, memory and network load of the servers, and history: use *System Monitor* in Management Client.
- Thresholds you set yourself.
