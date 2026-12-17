---
title: Smart bar
description: The smart bar of OpenXClient. One field, opened with Ctrl+K in both modes, that finds cameras, views, alarms, pages and commands and goes there.
---

The smart bar is one field in the middle of the screen. Type a few letters of what you look for and press
**Enter**: OpenXClient goes there, into the Viewing mode for cameras and views, into the Configuration for its
pages, switching the mode when it has to.

It opens in both modes:

- with **Ctrl+K**, also while you type in another field, or with the key you chose in the
  [Client Settings](#its-key),
- from the menu of the round button at the top right: **Smart bar (Ctrl+K)**.

The same key closes it again, and so do **Esc** and a press beside it.

![The smart bar over the Viewing mode with “gate” typed: cameras, a camera group, a view, alarms and a command](../../../assets/screens/smart-bar.png)

## Only one kind

The chips under the field (**Cameras**, **Groups**, **Views**, **Alarms**, **Configuration**,
**Users and roles**, **Commands**) show only that kind; a press on the chosen chip shows everything
again. With nothing typed a chip lists all of its kind, recent picks first. A chip is there only when
there is something of its kind.

The keys are at the foot of the bar.

## What it finds

| Kind | Where it goes |
| --- | --- |
| Cameras | The camera in the Viewing mode. A camera the Viewing mode does not show (switched off) opens its page in the Configuration. |
| Camera groups, **All cameras** | The group in the Viewing mode, up to 16 cameras |
| Views, XProtect views | The view in the Viewing mode |
| Alarms | The open alarms you may see; an alarm opens with its cameras ([Alarms](../../viewing/alarms/#an-alarm)) |
| Pages | Overview, servers, device groups, rules, alarm definitions, roles, users, logs, licences and the other pages of the tree of the Configuration |
| Recording servers, hardware, failover and mobile servers | Their page in the Configuration |
| Users, roles, user groups, work schedules | Their page in the Configuration; a user group opens its dialog |
| Commands | See below |

You see only what OpenXClient shows you elsewhere: the cameras and views Milestone lets you see, and the pages
of the tree of the Configuration. Pages of OpenXClient itself (user groups, work schedules, Activity, Log, Reports,
Connection) are there for administrators only.

A camera says how it is as the trees do: by its icon, with the word (offline, not licensed, disabled or unknown) in
the tip of its row. The grey text after a name says where it is (recording server and hardware, the
folders of a group or view).

### Commands

| Command | |
| --- | --- |
| **Viewing**, **Configuration** | The other mode |
| **Archive**, **Live** | What the Viewing mode shows, as recordings or live |
| **Go to a time…** | What the Viewing mode shows, in Archive at the date and time you type |
| **Alarms** | The list of the alarms in the Viewing mode |
| **Client Settings** | The [Client Settings](../../viewing/views/#client-settings), in the Viewing mode |
| **Light theme**, **Dark theme** | The other theme |
| **Full screen**, **Leave full screen** | The whole screen for OpenXClient |
| **Assistant** | XProtect Assistant (`http://127.0.0.1:8000`) in a new tab, when OpenXClient is opened on its own computer (`localhost`) and XProtect Assistant runs there too |
| **Ask the assistant…**, **Ask the assistant: “…”** | The [assistant](../assistant/), when an administrator set it up; the second asks what you typed |
| **Documentation** | This documentation, when the service carries it |
| **Sign out** | As in the menu of the corner |

Nothing in the smart bar deletes or changes anything at Milestone.

## How the rows are ordered

Every word you type must be found. A name that starts with it comes first, then a word inside the name that
starts with it, then the first letters of the words ("fdc" finds "Fake Dev Camera"), then the rest of the name,
then the grey text. A whole word counts more, so **cam 1** finds "Camera 1" before "Camera 10". What you chose
lately comes a little earlier, and the rows are grouped by kind. At most 50 rows are shown; type more to narrow
them.

With nothing typed, the bar shows what you chose lately (**Recent**, ten at most, kept in this browser for each
user), the commands and the pages.

## Keys

| | |
| --- | --- |
| **↑** **↓**, **Page Up** **Page Down** | Move through the rows |
| **Enter** | Go there |
| **Shift+Enter** or **Ctrl+Enter** on a camera | Its page in the Configuration (the cog at the end of the row does the same) |
| **Tab** on a camera | Choose it; **Enter** then shows all chosen cameras together in one grid. **Ctrl** + press does the same with the mouse. |
| **Alt+1** … **Alt+7** | Only the kind of that chip (again: everything); **Alt+0** everything |
| **Esc** | Forgets the chosen cameras first, then the chip, then closes the bar |

## Its key

The key is a setting of this browser: **Client Settings** › **Smart bar**. Press the button and then the keys you
want, for example **Ctrl+Shift+P**; **Esc** keeps the key there was. A key needs **Ctrl**, **Alt** or the
Windows key with it, or is one of **F1** to **F12**. Keys the page or the browser uses are refused with a
sentence: **Ctrl+F**, **F2**, **F5**, **Delete**, **Esc**, the arrow keys, **Space**, **Enter**, **Tab**, **Alt** with a digit (it chooses a tab or a chip), the keys of
editing text (**Ctrl+C**, **Ctrl+V**, …) and keys the browser keeps for itself (**Ctrl+W**, **Ctrl+T**, **Ctrl+N**,
**F11**, **F12**).

The Client Settings are in the Viewing mode (the menu of its corner, or the command **Client Settings** of the
smart bar there). The key works in both modes.
