# Contributing

Bug reports, ideas and pull requests are welcome.

## Reporting a bug or asking for a feature

Open an [issue](../../issues/new/choose) and pick a form. For a bug, the app version, the board and the exact steps
matter most. Do not report security problems in an issue: see [SECURITY.md](SECURITY.md).

## Changing the code

1. For a large change, open an issue first to agree on the approach.
2. Set up the project with the [developer guide](docs/DEVELOPERS.md#running-in-development). No board is needed:
   `npm run demo` runs the app with simulated ones.
3. Follow the [conventions](docs/DEVELOPERS.md#conventions). Code, comments, docs and commits are in English.
4. Run `npm test` (UI and Rust).
5. Open a pull request. Say what you tried on a real board and what you could not.

Flashing, resets and disconnects act on real hardware: they must always be explicit actions of the user, never side
effects.

## License

Contributions are published under the project's license, the [GNU GPL v3.0](LICENSE).
