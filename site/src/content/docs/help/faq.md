---
title: FAQ
description: Short answers about OpenXClient. What it is, what it costs, which XProtect versions it works with, and what it does not do.
---

## What is OpenXClient?

A web client for Milestone XProtect 2026: one Windows service, used from a browser, for administration and for
viewing. See [What OpenXClient is](../../start/introduction/).

## Is it from Milestone?

No. OpenXClient is an independent open source project, not affiliated with, sponsored by or endorsed by
Milestone Systems A/S. It uses the documented interfaces of XProtect.

## What does it cost?

Nothing. It is open source under the MIT licence. You need your XProtect licences as before.

## Which XProtect versions work?

XProtect 2026 R1 and R2. It is built and tested for 2026 only; older versions are not supported.

## Does it replace Management Client or Smart Client?

No. It covers daily administration and everyday viewing in a browser. For Smart Wall, audio,
bookmarks, evidence locks and much else you still need Milestone's clients. The
[feature completeness](../../project/feature-status/) page lists item by item what is there.

## Does it change my XProtect system?

Only what you change in it, with your login, and what work schedules do: activating and deactivating the basic
users you put on a schedule. It installs nothing on the management server besides itself, if you install it
there, and keeps no copy of your configuration.

## Can I watch recordings?

Yes. The [Viewing mode](../../viewing/views/) has live pictures, the [archive](../../viewing/archive/) with a
timeline, [PTZ](../../viewing/ptz/), snapshots and [exports](../../viewing/export/) of up to 16 cameras as
MP4, Matroska or still images.

## Who can sign in?

Milestone basic users and Windows accounts whose role allows *Connect* and *Read* under Management Server. See [Signing in](../../start/signing-in/).

## What does somebody see who is not an administrator?

The Viewing mode with their cameras, and in the Configuration what Milestone lets them read. User groups, work
schedules, reports, Activity, the log and the connection are for administrators only. See
[What you may do](../../start/signing-in/#what-you-may-do).

## Where must the service run?

On any Windows computer that reaches the management server and the recording servers. Often that is the
management server itself.

## Does the browser need access to the recording servers?

No. The browser talks to the OpenXClient service only; video comes through it.

## Does it need the internet?

No. The page loads nothing from outside, and this documentation is served by the service itself.

## Why does my browser warn about the certificate?

The service made its certificate itself. Use one of your own or trust it; see
[Certificate and HTTPS](../../start/installation/#certificate-and-https).

## Why does Windows warn about the installer?

It is not signed. Check it against the checksum of the release; see
[Download](../../start/installation/#download).

## Why does OpenXClient need a service account when I sign in with my own?

Because some things run when nobody is signed in: above all the work schedules, which activate and deactivate
users at every shift, and the scheduled reports. What you change yourself always goes with your own login. All it does:
[The service account](../../start/signing-in/#the-service-account).

## Where are passwords stored?

Passwords of people: nowhere, they are in memory while you are signed in. The password of the service account:
in the database of the service, sealed for the Windows account of the service. See [Security](../security/).

## Why does saving permissions take so long?

Milestone handles them one device at a time, and more than one a second overloads the management server. See
[Roles](../../guide/roles/#devices).

## Can I use it on a phone?

The page works in a mobile browser, but it is laid out for a desktop screen.

## How do I report a bug or ask for a feature?

Open an issue in the repository of the project on GitHub. For a security problem follow `SECURITY.md` there.
