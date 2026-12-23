---
title: Assistant
description: Ask OpenXClient in your own words. A helper on the computer of the service turns the question into a plan of OpenXClient steps, which you check and run.
---

The assistant takes a question in your own words, such as "switch off Gate and Yard" or "add anna to the role
Operators", and answers with a plan: the steps OpenXClient would take, in words. Nothing changes until you press
**Run**. Every step then goes through the same pages and checks as when you do it yourself, with your own sign-in,
and each one is written to Activity.

## Setting it up

The words are turned into a plan by a helper on the computer of the service: a
[llama.cpp](https://github.com/ggml-org/llama.cpp) server, or any other program that offers the OpenAI chat
interface. It is installed and started apart from OpenXClient.

An administrator enters its address under **Connection › Assistant**, for example `http://127.0.0.1:8080`. Only an
address on this computer is taken (`localhost`, `127.0.0.1` or `[::1]` with a port), as the question goes to the
helper in plain words. An empty address switches the assistant off.

## Asking

Open the [smart bar](../smart-bar/), type your question and choose **Ask the assistant: “…”**, or choose the
command **Ask the assistant…** and type it there. On a processor an answer can take a few minutes; the dialog says
whether the question waits for others or is being answered. Closing the dialog cancels the question.

## What it can do

- show cameras, a camera group, a view or the alarms, and open a page of the Configuration,
- enable, disable and rename cameras,
- add cameras to a camera group and take them out,
- add users to a role and take them out,
- let basic users sign in, or stop them,
- download the camera report,
- answer how the system is: which cameras are offline, have a problem, are online but not recording now, or have
  recording switched off; which storages are nearly full or not available; which recording servers are not connected;
  which cameras use the most space; which cameras were down in the last week, and how long
  ("which cameras are offline?", "what camera is using the most space?"). The answer stays in the dialog, with up to ten names,
- set the frame rate of cameras,
- rename several cameras by a pattern, in which `{name}` is the old name and `{n}` counts from 1,
- make a role for live view, playback or export,
- schedule a [report](../../guide/reports/), the health reports too (administrators): which report, every day, week or month, the time and the
  folder are shown before **Run**.

What it cannot do, it says in one sentence. A plan that only shows something runs at once.

## Names

The plan names things by your words. OpenXClient looks for them among what it shows you: the one of that name, or
else those whose name holds the word. When a word fits several, choose the one you mean, or "All" where the step
takes several things ("show the city cameras" shows all of them at once); a word that fits nothing is shown in red,
and the plan does not run until every name is chosen. Ask again with the right name.

## Limits

- One open question per person, eight for everybody; ten questions a minute.
- The helper answers one question at a time, within five minutes.
- A plan has at most 20 steps.
