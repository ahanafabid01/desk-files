<div align="center">

# Desk Files

**A fast, light file manager for Windows that can open instead of File Explorer.**

[![Build](https://github.com/ahanafabid01/desk-files/actions/workflows/build.yml/badge.svg)](https://github.com/ahanafabid01/desk-files/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/ahanafabid01/desk-files)](https://github.com/ahanafabid01/desk-files/releases/latest)

[**Download the latest version**](https://github.com/ahanafabid01/desk-files/releases/latest) · [Changelog](CHANGELOG.md) · [Report a problem](https://github.com/ahanafabid01/desk-files/issues)

![A folder in the details view, with the sidebar, drives and address bar](docs/images/details.png)

</div>

## Features

- **Tabs**, an address bar you can click or type in, and a sidebar with your folders, drives and pinned places.
- **Details or pictures**, with the previews Windows makes.
- **Search:** filters the folder as you type; Enter also looks in the folders inside. Patterns such as `*.jpg` work.
- **The full right-click menu**, including what your other programs add to it.
- **Safe file operations:** nothing is overwritten without asking. Deleted files go to the Recycle Bin. Name clashes, missing permission and
  everything else that needs a decision go to Windows, with its usual questions.
- **Copies and extracts faster:** 1,500 small files are copied in about 1 second and unzipped in about 2. Windows' own copying took 8 to 15
  seconds and its unzipping 11 to 16 on the same PC. One big file is copied at the speed of your drive, as before.
- **Also opens** zip files, network places, phones and the Recycle Bin.
- **Replaces File Explorer:** if you want, everything that opens a folder opens it here instead.
- **Light on your PC:** one 0.6 MB program, about 10 MB of memory, no CPU while idle. A folder with 20,000 files opens in under a second.
- **Private:** no adverts, no account, no telemetry, no internet use of its own.

![The same folder as pictures, in light mode](docs/images/pictures.png)

## Install

1. Download `DeskFilesSetup.exe` from the [latest release](https://github.com/ahanafabid01/desk-files/releases/latest).
2. Run it and follow the steps. Windows asks for administrator rights, because Desk Files goes into Program Files.

Prefer not to install? Download `DeskFiles.exe` and run it from any folder. Replacing File Explorer needs the installed version.

> [!NOTE]
> The files are not code-signed, so Windows may show "Windows protected your PC". Choose **More info**, then **Run anyway**.
> Each release lists SHA-256 checksums so you can check your download.

**Requires** 64-bit Windows 10 or Windows 11. Tested on Windows 11.

**To remove it,** open Settings > Apps > Installed apps > Desk Files > Uninstall. Folders open with File Explorer again.

## Shortcuts

| To | Press |
|---|---|
| Go back, forward, up | Alt+Left, Alt+Right, Alt+Up |
| Type an address | Ctrl+L |
| Search | Ctrl+F |
| New tab, close tab, next tab | Ctrl+T, Ctrl+W, Ctrl+Tab |
| New window, new folder | Ctrl+N, Ctrl+Shift+N |
| Rename, delete, properties | F2, Del, Alt+Enter |
| Undo a rename or move | Ctrl+Z |
| Show hidden files | Ctrl+H |
| Pictures, details | Ctrl+Shift+2, Ctrl+Shift+6 |

Undo covers renames and moves made in the same window. To get a deleted file back, open the Recycle Bin and right-click it.

## Replace File Explorer

Tick **Use Desk Files instead of File Explorer** during setup, or turn it on in the ⋯ menu. Then Desk Files opens for folders, drives,
Win+E, "Show in folder" in browsers and other programs, and programs that start File Explorer themselves. It changes only your own
account's settings, and turning it off or uninstalling puts them back.

Windows has no setting for that last kind. A small helper (`DeskFiles.exe --watch`) starts when you sign in, notices when a File Explorer
window opens, opens the same place in Desk Files and closes the other window. You may see it for a moment.

The helper does the same for the **Open, Save and Select folder windows inside other programs**, such as attaching a file in a browser. It hides
the window from Windows, shows Desk Files, and puts your choice into the hidden window, so the program gets it the usual way. For the other
window, choose **Use the window from Windows this time** in the ⋯ menu.

Some things stay with Windows: the desktop and taskbar, which are part of `explorer.exe`, Control Panel, and Open and Save windows that have
extra options (such as the encoding in Notepad), have the old design, or belong to a program that runs as administrator.

## Build from source

You need [Rust](https://rustup.rs) and [Inno Setup 7](https://jrsoftware.org/isinfo.php). No other packages are used.

```bat
git clone https://github.com/ahanafabid01/desk-files.git
cd desk-files
build.cmd
```

This runs the tests and creates `DeskFiles.exe` and `DeskFilesSetup.exe`.

## Project structure

| Path | Contents |
|---|---|
| [`src/main.rs`](src/main.rs) | The window, tabs, sidebar and commands |
| [`src/view.rs`](src/view.rs), [`src/draw.rs`](src/draw.rs) | The file list and drawing |
| [`src/folder.rs`](src/folder.rs) | Reading, sorting and searching folders |
| [`src/shell.rs`](src/shell.rs) | Everything done through Windows: menus, copying, dragging, previews |
| [`src/replace.rs`](src/replace.rs) | Opens folders here instead of in File Explorer, and undoes it |
| [`src/fast.rs`](src/fast.rs), [`src/unpack.rs`](src/unpack.rs) | Copies many files at once; extracts archives |
| [`src/picker.rs`](src/picker.rs) | The Open, Save and Select folder windows of other programs |
| [`src/takeover.rs`](src/takeover.rs), [`src/answer.rs`](src/answer.rs) | Takes over File Explorer windows; answers "Show in folder" |
| [`src/win.rs`](src/win.rs) | The parts of the Windows API in use |
| [`tools/setup.iss`](tools/setup.iss) | The installer |
| [`packaging/`](packaging) | Package definition |
