---
title: AI assistant
description: Ask the smart bar of OpenXClient about your video system in your own words, with a model of your choice, and let it show and open what it names.
---

The AI assistant answers questions in the [smart bar](../smart-bar/), such as "do all cameras use H.264?" or
"show the entrances yesterday at 22:15". It reads what you may see, answers in your language, shows what it
names as rows and opens things for you.

It **changes nothing by itself**. Where an administrator allows it, it [proposes changes](#changes) that are made
only when you press them.

OpenXClient brings no model. You give it the address of a server that speaks the OpenAI chat API with tools, or Claude's: a
service in a cloud, or a model on your own computer or network. Until an administrator sets one up, the smart
bar is as it is without it. [Models for the assistant](../assistant-models/) lists local models from the community.

## Set it up

For administrators: **Configuration** › **System** › **OpenXClient** › **AI Assistant**.

1. Press **Add assistant** and choose the **Provider**: Claude, OpenAI, Ollama, LM Studio or llama.cpp (the last
   three on the computer of the service). It fills in the name and the address. For another server, or one of these
   on another computer, choose **Other** or change the address.
2. Enter the **Key**, when the server asks for one, and press **Connect**. Then choose the **Model**. A model that
   is not in the list, or of a server that lists none, can be typed.

   | Field | |
   | --- | --- |
   | **Name** | Shown under each answer |
   | **Address** | The base of the API. OpenXClient adds `/chat/completions` (for Claude `/messages`) and `/models`. No `?` and no login in it. |
   | **Key** | It is stored encrypted and never shown again. |
   | **Model** | The name the server knows the model by |
   | **Allow untrusted certificate** | For a server of your own with a certificate of its own. Switch it on before **Connect**. |

   Claude is asked through its own Messages API (when the address is on `api.anthropic.com`), which keeps the
   unchanging instructions and tool list cached.
3. Press **Test**. It sends one small question that names nothing of your system, and says how long the answer
   took and whether the model calls tools. A model that calls no tools cannot read anything here.
4. For an address that is not the computer of the service, tick **Names and settings are sent to** *host*.
5. Under **Used by**, choose who may ask this assistant: **Administrators**, user groups and single users. A new
   entry starts with the administrators ticked.
6. Press **Add**. The entry is switched on; its row switches it off and on. Several entries can be on at once, each
   for its own people.

Under **What it may do**, **Answer questions and open things** is on from the start and counts for all entries. The
switch **Propose changes** is off from the start; see [Changes](#changes). **Include disabled devices** is off: the assistant leaves out devices
that are switched off unless you ask about them. Some of its lists still hold them, marked as disabled.

A person who is chosen sees the assistant within a minute.

The service itself calls the address, never your browser. It uses no proxy and follows no redirect. Over
`http://` the key and everything sent cross the network readable.

## Ask

![The smart bar with the answer to “Do all cameras use H.264?”: the answer in words on the left, the counts and the cameras in groups on the right](../../../assets/screens/assistant-answer.png)

Open the smart bar (**Ctrl+K**), type your question and press **Enter** on the row **Ask**. The row comes first
when you type three words or more, or a question mark, or when nothing is found. With the chip **Assistant**
every **Enter** asks.

While it works, moving dots show it, and a grey line for each lookup says what it reads. Then comes the answer, with lists and
tables where they help, and the name of the assistant, with a sign when the model is not on the computer of the
service. What it has to show (rows you can open, in groups, and counts) stands beside the answer in a wide window,
else under it. A name in the answer that is one of those rows can be pressed. Links and pictures are never shown.
Type and press **Enter** to ask on.

When you may use more than one assistant, the field has a small chooser with their names at its right end: choose
there, or press **Alt+P** for the next one. The choice counts from your next question and is remembered in this browser.

| Key | |
| --- | --- |
| **Enter** on **Ask** | Ask |
| **↑** **↓**, then **Enter** | Open one of the rows of an answer |
| **→** **←** | Open or close a group of rows |
| **Page Up**, **Page Down** | Scroll the talk, when rows stand beside it |
| **Alt** and the number of the chip **Assistant** | Always ask |
| **Esc** | Back to finding; the talk is kept |
| **Alt+Delete** | Clear the talk |

The talk goes on while the bar is open: ask as often as you like. Closing the bar ends it, and the next time the
bar opens empty. To start anew without closing, press the bin at the right end of the field, or **Alt+Delete**.
It is not stored.

## Changes

![A proposed change: the card “Rename 4 cameras” with each name before and after, and the buttons to accept or dismiss](../../../assets/screens/assistant-change.png)

With **Propose changes** on, you can ask for changes such as "rename my cameras Gate 1 to Gate 4" or "set the
entrance cameras to 10 frames a second". The assistant can propose:

- new names and descriptions of cameras, new names of microphones, speakers, metadata devices, inputs and outputs,
- switching these on or off (a disabled camera stops recording; it is not deleted),
- codec, frame rate and resolution of one stream of cameras, as far as each camera offers them.

It shows a **card**: what would change, before and after, and what cannot be changed, with why. Nothing is changed
until you press its button, such as **Rename 4 cameras**. **Dismiss** throws it away. **Enter** in the field never
presses it: click the button, or reach it with **Tab** and press **Enter**.

The changes are made with **your** login, as if you made them in the pages: what Milestone does not allow you is
refused and said for each thing. A thing that somebody changed meanwhile is left alone. A card can be pressed once and
for ten minutes. It holds at most 200 changes. Check the card: a model can choose the wrong camera.

Every change is written into **Activity**, marked **Assistant**.

For other changes it says that it cannot, and can open the page where you make them.

## What it can do

- **Answer questions** about cameras and their streams and state, hardware and devices, servers and storage,
  users, roles and permissions, rules and events, alarms, recordings, views, dashboards and maps, licences,
  logs and statistics.
- **Show** what it names as rows.
- **Open** cameras (up to 16), camera groups, views, dashboards, maps, alarms and pages of the Configuration,
  live or at a time in the recordings.
- **Change this browser**: the theme and the Viewing settings of the
  [Client Settings](../../viewing/views/#client-settings).

It asks with **your** login: Milestone and OpenXClient decide what it may read, as they do for the pages. A
model can be wrong. Where it matters, open the page and look.

## What is sent to the model

Each question sends the address:

- your question and the talk before it,
- the time of the service's computer,
- what the assistant read to answer: names, descriptions, settings and states of things, names of users and
  roles, lines of Activity and of logs (which name users and may hold network addresses).

Fields that hold passwords, keys, tokens or licence codes are taken out before the model sees an answer; what
somebody typed into a name, a description or your question is sent as it is. Never sent: pictures, video or sound,
and the finds of metadata searches. Your own name is not added to the question, though it may appear in what was read.

What a question needs leaves your site when the model is not on your own network. Whether that is allowed for
your data is for you to decide.

The log of the service holds who asked, how long it took and which lookups ran, never the question or the
answer. Some lookups are written into Activity or into the logs of Milestone, as when you open those pages
yourself.

## Limits

| | |
| --- | --- |
| Questions | 10 a minute for each person |
| Cards of changes | 200 changes each, pressed once, within ten minutes |
| Answers at once | One for each person, four for everybody |
| One answer | At most 5 minutes, 16 steps and 40 lookups |
| One talk | About 200 messages; the oldest questions are let go, and earlier lookups are shortened |
| One lookup | 64 KB given to the model; a very large answer is refused and the model is told to ask for less |

All limits are on [Limits and settings](../../help/limits/#ai-assistant).
