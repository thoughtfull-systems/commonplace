# Building Commonplace with Nix

Run these commands from the repository root. Nix flakes in a Git checkout include tracked
files, so make sure new source files are included when testing a local change.

## Develop

Use `devenv shell` or `nix develop` on Linux. Both shells provide GTK, libadwaita,
pkg-config, mold, cargo-nextest, sccache, and a private Sway test display.

```sh
devenv shell
cargo run --locked -p commonplace
cargo test --locked --workspace
commonplace-test-display cargo test --locked -p commonplace desktop::tests::capture_edit_process -- --ignored
```

A source build defaults to the development channel. The two channels use separate
application IDs and data directories under `$XDG_DATA_HOME` (default `~/.local/share`).
Keep each test instance in a distinct `COMMONPLACE_HOME` if overriding those defaults.

| Package | Executable | Default directory |
| --- | --- | --- |
| `commonplace-dev` | `commonplace-dev` | `commonplace-next-dev` |
| `commonplace` | `commonplace` | `commonplace-next` |
| `commonplace-headless` | `commonplace` | `commonplace-next` |

For Android the pinned devenv profile adds the Rust Android targets, cargo-ndk, JDK,
Gradle, SDK, and NDK. Run the following outside the Linux development shell.

```sh
devenv --profile android shell -- ./android/build.sh
```

## Firefox

See [the web clipper](../firefox/README.md) for the development and production XPIs and native messaging host registration.

## Package and test

```sh
nix build .#commonplace-dev
./result/bin/commonplace-dev --help
nix build .#commonplace
nix build .#commonplace-headless
nix flake check
```

The flake pins nixpkgs and Crane. Desktop production, development, and workspace tests
reuse one `buildDepsOnly` result. The headless package has a separate dependency cache
with the GTK feature disabled. A change to Rust source alone leaves both caches intact.
On machines with limited memory, add `--max-jobs 1 --cores 2` to a Nix build.

For local Cargo development, the shells apply sccache to external dependencies and
leave incremental compilation enabled for workspace crates. A new linked worktree
can seed its own `target/debug` via copy-on-write from the main checkout when entering
the shell at the root. If the filesystem cannot reflink, the main checkout is building,
or the target directory already exists, the shell leaves Cargo to build normally.

## Run a headless peer

For a standalone instance, run `commonplace serve` in the foreground. Run
`commonplace status` as the same user with the same data directory to contact it over
the local Unix socket. The server and GUI share a single writer per directory.

For an always-on NixOS machine, make this repository a flake input named
`commonplace` and add the module to the machine's configuration. An example
`modules` list inside the flake's `nixosSystem` call follows.

```nix
modules = [
  commonplace.nixosModules.default
  ({ config, ... }: {
    services.commonplace = {
      enable = true;
      port = 48084;
    };
    # Optional on a dedicated sync machine. Installs the matching CLI.
    environment.systemPackages = [ config.services.commonplace.package ];
  })
];
```

The module starts `commonplace.service` as the system user `commonplace` and keeps
state under `/var/lib/commonplace`. Setting `port` selects a fixed IPv4 UDP port
through `COMMONPLACE_PORT`. Omitting the option lets the transport choose a port.
The module leaves firewall policy to the host. Allow incoming traffic for the chosen
port on the trusted LAN interface if necessary.

With the CLI installed as above, use the service account and directory to inspect
and pair the running instance. Start the service before using the CLI, since the
CLI can launch its own instance if no process owns the socket.

```sh
systemctl status commonplace.service
sudo -u commonplace env COMMONPLACE_HOME=/var/lib/commonplace commonplace status
sudo -u commonplace env COMMONPLACE_HOME=/var/lib/commonplace commonplace invite --qr
```

The invitation grants access to the server's default space. Keep the ticket private.
If an existing device already has the space you want to replicate, create an invitation
there instead. On the server, run the following, paste the ticket and send EOF with
Ctrl+D. This avoids recording the ticket in the shell history.

```sh
sudo -u commonplace env COMMONPLACE_HOME=/var/lib/commonplace commonplace join -
```

An always-on peer receives synced changes, including deletions. Keep an independent
backup of the state directory. Stop the service for a consistent file-level copy, or
take an atomic filesystem snapshot. Exclude the transient `instance.sock` socket.
Protect the backup as private data because it contains the device identity key and
notes. Restore a device identity to only one active instance.
