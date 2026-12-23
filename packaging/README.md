# Packaging

Files for the installers, which `.github/workflows/installers.yml` makes.

- `linux/`: menu entry, file type and description for software centres. `scripts/make-linux-packages.sh`
  packs them.
- The Windows setup is described in `crates/trace-app/Cargo.toml` (`package.metadata.packager`).
- The icon is drawn in `crates/trace-app/assets/icon.svg`; `icon.png` and `icon.ico` are made from it.

## Try an update
In a container or a virtual machine, never on your own computer:

1. Build with `TIMESAVER_BUILD=1 TIMESAVER_UPDATE_URL=http://127.0.0.1:8099/latest`, pack with
   `scripts/make-linux-packages.sh 1` and install the `.deb`.
2. Do the same with number 2, but do not install it. Put the `.deb` into a folder with a file `latest`, in the
   format of GitHub's answer about a release, and serve the folder on port 8099.
3. Put a `pkexec` that only runs its arguments at the front of `PATH`.
4. Send `/opt/timesaver/trace-app --remote-control` the clicks "Help", "Check for updates", "Download update"
   and "Restart and update", with `wait` after each question. `/opt/timesaver/build.txt` must become 2.
