---
title: Alarms
description: The alarms of XProtect in the Viewing mode of OpenXClient. The list, the number of new alarms, an alarm and its cameras, acknowledge, put on hold, close, assign, change the priority and comment.
---

The alarms of XProtect are in the Viewing mode. The switch **Cameras** | **Alarms** at the bottom of the side
changes what the side shows; the browser remembers the choice. **Alarms** carries the number of new alarms you
may see; with none, there is no number.

Milestone decides which alarms you see and what you may do with them: OpenXClient asks with your own login.
Alarms need the Alarm Manager in the licence of XProtect. Without it, or without the permission of your role, the
list says "Milestone does not offer alarms here: …" or "Milestone does not allow you to see alarms."

## The list

The newest alarm comes first. Each row is one line: an icon for the state (a bell for **New**, a tick for
**In progress**, a pause sign for **On hold**, a ticked circle for **Closed**) in the colour of the priority (High red,
Medium orange, Low grey), the name of the alarm (bold while it is new) and its time. Point at a row to read its
priority, state and source.

![The list of alarms beside a view, with the number of new alarms on the switch](../../../assets/screens/alarms.png)

- **Search alarms…** finds alarms by name, message and source (**Ctrl+F** while the list is shown).
- The state beside it: **Open** (New, In progress and On hold together; the start), **New**, **In progress**,
  **On hold** or **Closed**. Closed alarms are shown only under **Closed**.
- The filter button after it keeps filters you use often: **Save this filter…** keeps the state and the search under a
  name, a press on a name puts them back, and **Delete a saved filter** takes one away. Up to 20, kept in this browser
  for you.

| | |
| --- | --- |
| Press an alarm | It is chosen. |
| **Ctrl** + press, **Shift** + press | Add an alarm to the choice, or take a range. **Esc** empties the choice. |
| Double press, **Enter** | The alarm opens. |
| Arrow keys, **Home**, **End**, **Space** | Move in the list and choose. |
| Right mouse button, or the menu key | **Acknowledge**, **Put on hold**, **Close…**, **Assign to me**, **Assign to…**, **Priority**, and **Open** for one alarm |

The menu offers what still fits the chosen alarms: an alarm that is in progress is not acknowledged again, a closed
one is not put on hold. With several alarms chosen an action is done to each chosen alarm it fits, with one question; when
Milestone refuses some, the message says how many were not changed and why.

## An alarm

An alarm opens with a double press, **Enter**, **Open** in its menu or a press on the message of a new alarm. Its
dialog opens:

- **Its cameras play inside the dialog**: the cameras of the alarm and of its alarm definition that you may see, four
  at most. **Live** shows them live; **At the alarm** plays their recordings from the moment of the alarm, with
  pause and **From the alarm** to start again. The grid of the Viewing mode stays as it is. When a
  [user group](../../guide/user-groups/#ask-for-a-reason) of yours asks for one, a reason is asked first.
- **A dialog** shows its number, message, source, time, priority, state, who it is assigned to and
  its history (when, who, what changed, the comment), and the buttons **Acknowledge**, **Put on hold**,
  **Close…**, **Assign to me** and **Comment**. **Change…** beside the priority and **Assign to…** beside the
  person it is assigned to change these two. What is typed into **Comment** goes along with any of them. The
  dialog waits until Milestone has the change and then shows it.

![An alarm at the moment it was raised: two cameras, a short timeline, its facts, its history and the actions](../../../assets/screens/alarm-dialog.png)

**Close…** asks for a comment and, when Milestone keeps reasons for closing, the **Reason for closing**. An alarm
definition can make the reason or the comment necessary; the dialog says so before anything is sent.

**Assign to…** lists the people whose role in Milestone may see the alarm, and **Nobody**. Administrators are in the list
when the alarm definition has **Assignable to administrators** switched on. With several alarms chosen it lists who may
see all of them. Members of a Windows group that is in a role are not listed: Milestone does not name them. When an
alarm is assigned to nobody, its history has an entry with the time and who did it, but Milestone does not write what was changed.

After a role was made in Milestone it can take about half an hour until its users can change alarms and are in this list.

The address names the alarm (`#viewing/alarm/<id>`): a link opens it for whoever may see it.

## New alarms

The list follows XProtect every 5 seconds while the Viewing mode is on the screen and the browser tab is in sight.
A new alarm shows a message "New alarm: <name> – <source>"; a press on it opens the alarm. Several at once are one
message ("3 new alarms") that shows the list.

With **Sound for a new alarm** in the [Client Settings](../views/#client-settings) two short quiet tones come with the
message, once for several alarms and once when OpenXClient is open in several windows of the browser. The setting is off
at first. A browser lets a page make sound only after something was pressed in it: press anywhere in the page after
loading it.

Alarms that were there when the page was opened are not announced.

## What is written down

Every change is an entry in Activity, also when Milestone refused it: "Alarm acknowledged", "Alarm put on hold",
"Alarm closed" (with the reason), "Alarm assigned" (to whom), "Alarm priority changed" (from which to which) and "Alarm commented", each with the number and name of the
alarm.

## Not built

Alarm definitions are made under [Rules and events](../../guide/rules-events/#alarm-definitions) in the
Configuration; priorities, states and reasons for closing are set up in the Management Client. Alarms are not
deleted, and there is no map of alarms.
