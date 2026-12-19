# Security

## Supported versions

Only the [latest release](../../releases/latest) gets security fixes.

## Reporting a problem

Report it [privately](../../security/advisories/new), not in a public issue. Include the version, the steps to
reproduce it and what an attacker could do.

## What to expect from the app

By default the app listens on the local network with no PIN: anyone on that network can see and control the consoles,
flash boards included. This is documented behavior. On a shared network, set a PIN or keep the app local-only; see
[remote access](docs/manual/09-remote-and-mobile.md). A way around the PIN, or a web page that can control the boards,
is a security problem.
