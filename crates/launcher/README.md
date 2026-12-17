# launcher

The small program the Start menu and desktop shortcuts open: the project browser and the update panel.

## Status

Phases 2 and 3 done (both gates accepted by the owner): the project browser (folder tree, project grid with real pictures, search, Open…, New project with presets, rename, move, remove from list, delete to the recycle bin), the version panel (check, Update, Skip this version, Automatic updates), the crash-recovery prompt, and rolling back a version that fails to start. Updates install themselves: a verified download is installed the next time the launcher starts, or at once with "Restart to update". A card says when a project's media is missing; finding it again is done in the editor.

## Behaviour

1. Logs to `<data folder>/logs/launcher.<date>.log` and writes a crash report to `crash-reports/` if it panics, through `diag::start_helper` (no crash detection; that belongs to the editor).
2. Opens its window through the [graphics](../graphics/) crate, as the editor does: on Windows Vulkan first, Direct3D 12 when Vulkan reports an error, and its own start markers (`starting/launcher-vulkan/`, one per process) for a driver that crashes or freezes instead. See Graphics below.
3. In an installed copy, installs an update downloaded on an earlier run (`updater::apply`), checking its signature and checksum again first. The launcher itself is replaced later, once the new version has started properly, so a broken update can never take the recovery with it. Only when the update's manifest needs a newer launcher is it swapped in at once (after its `--self-test`) and started instead, with the same arguments. The window then says "Updated to x.y.z"; a failure is shown in the error strip and the old version keeps working.
4. With a project file as argument (`launcher trip.kiria`), starts the editor with it at once, lists it for next time and checks for updates. Being offline never delays this.
5. Otherwise opens the browser window:
   - **Top bar** from `ui-kit` (`TitleBar`): logo and name centred, settings on the right.
   - **Left**: All projects, then the three folder groups and "+ Add folder". On the first run a `<name> projects` folder is made in Documents. Right-click a folder to show it or remove it from the list.
   - **Bottom left**: the version panel (`updates.rs`).
   - **Main**: the 3-wide grid of project cards, most recently used first, with search, Open… and New project. Click selects, double-click or Enter opens, right-click offers Open, Rename…, Move to, Show in file manager, Remove from list and Delete project….
6. Opening a project starts the editor with its path, notes the time in the index and closes the window. A download still running finishes before the process exits.
7. In an installed copy the launcher then waits, without a window, up to 20 seconds for the editor to report that its first window is on screen (`updater::health`). Two failed starts in a row switch back to the previous version, mark the failed one so it is never offered again, and open the launcher to explain (with Report the problem and Show crash reports).
8. Only one launcher updates at a time (`updater::UpdateLock`): installing a waiting update, downloading one, and after a good start replacing the launcher and removing old versions each take the lock first. Opening two projects at once starts two launchers; the one that finds the lock taken skips that step this time, notes it in the log, shows no error (the version panel says "Updating in another window") and opens normally. How the editor's start went is always recorded, even while another launcher downloads: that step has a short lock of its own (`updater::StartCheckLock`, waited for a few seconds), so failed starts are counted and a version that keeps failing is rolled back.
9. Finding projects on disk, renames, moves, deletes, showing a folder in the file manager and update checks all run on worker threads (`work.rs`), file dialogs on threads of their own (`ui_kit::file_dialog::ask`), and update choices are written to `updates.ron` by a `project::disk::Keeper` on a thread of its own (whole or not at all, flushed before the process exits); the interface thread only reads the index. Each write and each check reads `updates.ron` afresh and lays over it only the choices made in that window (a write holds the lock between launchers from the read to the write, `updater::UpdatePrefs::change`, through the keeper's `keep_written`), so a version another launcher marked as failing to start is never offered or written away.

## Renaming, moving and deleting a project

A project is its file plus the files kept beside it: the autosave file and its starting point, unsaved work set aside after a crash, unfinished saves and writes, backups from before upgrades, its picture, the timeline layout and the folder of saved versions. The list is in one place, `project::side_files`, and all three actions go by it.

- **Rename…** and **Move to** take every one of those files along, renamed to match. A file that can't follow (something is in the way, or it is in use) is reported in the error strip; the others still move and the project itself is complete. Nothing is ever overwritten: a name counts as taken while files that would belong to it are there.
- **Delete project…** first shows what would go: the project file and each file that belongs to it, with the folder they are in. **Move to recycle bin** then moves them there (the `trash` crate: the recycle bin on Windows, the trash on Linux), so a mistake can be undone by restoring them. The project leaves the list. If nothing of the project is left on disk, it is only taken off the list.
- **Recordings are never touched**: they are not on the list, and a file the project uses as media is left alone even if it is named like one of the project's own files. A card that stands for a file without the project extension can't be deleted, only removed from the list.
- A file that is already gone is fine. If the recycle bin refuses a file, deleting stops there and the error says which file, how many are already in the bin, and what to do; the project file goes last, so the project is still listed and deleting can be tried again.
- A project that is open in the editor right now is refused (rename, move and delete alike), going by the editors' session markers (one per editor process) and whether that editor is still running.
- With `--demo`, deleted samples go to a `Deleted samples` folder in the temporary folder, never to the recycle bin.

`--demo 14 --delete-dialog` opens the question for a sample project, for screenshots.

## Crash recovery

If an editor didn't close properly last time (its session marker is still there and its process is gone; markers of editors still running, such as one open on another project, don't count), the launcher says so at start-up:

- with unsaved work in the project that was open: **Kiria closed unexpectedly** with **Recover and open**, **Open last save** (the work is kept beside the project as `<file>.journal.discarded-<YYYYMMDD-HHMMSS>`, a new file each time, and the editor says so when it opens) and **Not now**;
- with nothing unsaved: a line under the header saying nothing was lost.

The markers of crashed runs are then cleared so the editor doesn't mention it again. Cards of projects with unsaved crash work say so, and opening one asks the same question. `--demo 8 --demo-crash` shows the window with sample projects; `--demo-dense` shows them in the Dense layout.

## Graphics

The launcher and the editor share one Graphics setting (`<data folder>/graphics.ron`) and one way of starting; all of it lives in the [graphics](../graphics/) crate.

- If the last start with Vulkan never drew a frame, this start uses Direct3D 12 without loading the Vulkan driver, and the window asks: **The window didn't open last time**, with **Keep Direct3D 12** and **Try Vulkan again next time**. Closing without answering keeps Direct3D 12. It waits for the rollback and crash-recovery windows if one of those is open.
- **Settings (⚙) → Graphics** has the same card as the editor's Settings: Automatic, Vulkan or Direct3D 12, for every window from the next start, and what is in use now. Diagnostics shows it on its first line.
- `--smoke-test`, `--screenshot` and `--demo` only read the setting and the marker: they write no marker, change no setting and ask nothing. `--self-test` answers before any of this.
- `--graphics-warning` shows the question although nothing failed, for screenshots.
- A Vulkan crash in the editor is one failed start for the health check below; the editor's next start avoids Vulkan and reports that it started, so no version is rolled back (`a_vulkan_crash_in_the_editor_changes_the_graphics_not_the_version` in `src/main.rs`).

## The update window

When a check finds a newer version, a window opens over the browser: **Update available** with **Download** and **Skip this version**. Download turns it into a progress bar (MB done of MB total; **Hide** lets it carry on in the background). When the download is checked, **Update ready** offers **Restart now** or **Later** (it installs the next time the app opens). With automatic updates on, the window opens straight at the progress bar. Closing it never cancels anything: the version panel at the bottom left offers the same choices.

`--update-window <available | downloading | ready>` opens it with a sample version, for screenshots.

## Where projects are saved

New projects go to one chosen folder, shown with a quiet "new projects" badge in the folder tree. On the first run that is the `<name> projects` folder made in Documents. It can be changed three ways:

- **Settings (⚙) → Projects → Save new projects in → Change…** picks any folder.
- **Right-click a folder → Save new projects here.**
- **New project → Browse…** saves one project anywhere; ticking *Save new projects here from now on* makes that folder the choice.

A folder picked this way is added to the Projects group (unless a listed folder already contains it), so its projects show up in the grid. While a project folder is open in the grid, New project suggests that folder instead.

Preferences are read from `<data folder>/updates.ron` (defaults: automatic, Stable channel) and `<data folder>/launcher.ron` (the folder for new projects). The theme and any changed shortcuts (Search, Settings and the user guide are the three the launcher uses) follow the editor's `settings.ron`, read at start; the Graphics choice is in `<data folder>/graphics.ron`, shared with the editor.

## Files

| File | What it holds |
|---|---|
| `src/main.rs` | Start-up: options, opening a project directly, or the browser window (opened with the first graphics system that starts) |
| `src/browser.rs` | The window: panels, folder tree, header, dialogs, keyboard, automated runs |
| `src/cards.rs` | The project grid and its cards; search filtering |
| `src/new_project.rs` | The New project dialog: Automatic settings by default (the first video imported decides), or one of the templates |
| `src/browser/settings_ui.rs` | Settings, drawn by `ui_kit::settings` like the editor's: tabs Updates (version and where updating stands, Stable releases / Betas too, Automatic updates), Projects (where new projects are saved, Change…), Look (the theme, which follows the editor's), Graphics (`graphics::SETTINGS`), Diagnostics (Diagnostics…, the log folder with Copy path) and Help (the user guide, `ui_kit::user_guide::SETTINGS`: Open shows it in the web browser; F1 does too, from anywhere in the launcher). Installed, the launcher sits above the versions, so it also looks for the guide in the current version's folder. `--settings <id>` opens it at a tab or setting and `--window-size 1280x800` sizes the window, for screenshots |
| `src/updates.rs` | The version panel, the update window (Update available → download bar → Update ready), and the background check and download. An AppImage whose file can't be tied to the running launcher (`updater::apply::appimage_left_alone`) is never updated, so it says so instead of offering a restart |
| `src/files.rs` | Creating, renaming and moving project files; the files that belong to a project move along. Moving a packaged project's file alone (its media stays behind) first makes its relative media paths full ones, in the project and its saved versions, so they are still found |
| `src/delete.rs` | Deleting a project: `plan` lists what would go, `run` moves it to the `Bin` (the system's recycle bin, or a folder for sample projects and tests) |
| `src/delete_dialog.rs` | The Delete project question and its steps: look for the files, ask with the list, move them |
| `src/editor_start.rs` | Starting the editor; showing a folder (or the folder holding a file) in the file manager with `os::show_folder` (run as a `Task`) |
| `src/thumbnails.rs` | The pictures on the cards: read on a worker (four at a time) when a card first shows, and again when its project changes |
| `src/work.rs` | `Task`: run work on a thread, pick the result up on a later frame |
| `src/demo.rs` | Sample projects in a temporary folder for screenshots and tests; the first has every kind of file a project keeps beside it |
| `src/recovery.rs` | Unsaved work left by a crash: reads the editors' session markers and project journals. Also whether a project is open in a running editor |
| `src/prefs.rs` | `LauncherPrefs` in `launcher.ron`: the folder new projects are saved in |
| `src/run_mode.rs` | Command-line options |
| `src/drill.rs` | `--update-step <report file>`: one start's worth of updating without a window (install what is waiting, look for a newer version and download it, start the editor and wait for it to work), then a `key=value` report. The release workflow's update drill is made of these |

## Trying it without installing

```sh
cargo run -p launcher -- --demo 14            # sample projects in a temporary folder
cargo run -p launcher -- --demo 200 --smoke-test
xvfb-run -a -s "-screen 0 1600x1000x24" target/debug/launcher --demo 14 --screenshot launcher.png
```

With `--demo`, opening a project only reports what would happen; the editor is not started and nothing outside the temporary folder is touched (a deleted sample goes to a folder there, not to the recycle bin).
