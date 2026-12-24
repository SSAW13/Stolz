[English](README.md) | [Русский](docs/README.ru.md) | [Español](docs/README.es.md) | [Deutsch](docs/README.de.md)

# Stolz · Team board

**Plan your tasks and finish them on time.**

Stolz is a desktop Kanban board for teams. Its name refers to Andrei Stolz from Ivan Goncharov's novel *Oblomov*. His drive is a counterpoint to Oblomov's inertia and inspires the app's focus on planning and following through.

Everyone opens the same board from a shared folder. The interface is available in English, Russian, Spanish, and German. A prebuilt copy runs without a Rust installation.

## Installation and first run

Build the app using the instructions below and put the executable in a shared SMB folder. Windows needs a working OpenGL driver. Linux needs X11 or XWayland, OpenGL, and a filesystem that supports file locking across machines and hard links.

1. The team lead opens the app first, enters their name, and chooses a secret login. **Generate** creates a random login. Save it before continuing. The app creates an encrypted `users.txt` next to the executable.
2. If `users.txt` is missing and data from an older board is still in the shared folder, setup asks for confirmation before deleting the old cards and comments. The app displays an error if the user file is damaged or unreadable.
3. The team lead opens **Users**, adds each team member, selects a role, and sets a unique secret login to share with that person. The same window lets the lead change a name, role, or login, or delete an account. After a login is changed, the user signs in with the new value.
4. Team members run the app from the same folder and enter the logins they received. There is no separate password. The board and user list update about every four seconds. **Refresh** requests an immediate update.

The app hashes secret logins with Argon2id and a salt and encrypts names and roles with XChaCha20-Poly1305. The app cannot display a saved login. If a team member loses theirs, the team lead sets a new one. Recovering lead access requires the lead's secret login or another lead with working access.

Set permissions on the shared folder. The team lead needs permission to create and replace `users.txt` in the root of the share. Other team members need read access to `users.txt` and read and write access to `kanban.lock`. Give participants write access to `board-data/` and reserve permission to modify or delete the user file for the lead. During setup, the lead also needs permission to create `board-data/` and remove the old journal when resetting the board.

### Upgrading from an older version

Close the old app on all computers, back up `users.txt` and `board-data/`, then replace the executable. When the new version opens a legacy plain-text `users.txt`, it asks you to set a secret login for the team lead. If the name matches exactly one previous team lead, that account is retained. Cards, comments, and assignee links are preserved. After setup, give existing team members new secret logins in **Users**.

## Interface settings

The gear button opens settings from the sign-in screen and the board. Choose Light, Dark, Dracula Edition, or Alucard Edition, then select a language. English, Russian, Spanish, and German are available. Changes apply immediately and are saved in the current computer user's profile. The bottom of the settings window lists the creator, GitHub link, version and license.

## Working with tasks

| Action | Team lead | Assistant team lead | Developer |
| --- | --- | --- | --- |
| Create a card | Yes | | |
| Assign a card | Any team member | Assign a developer to an unassigned idea or reassign a card from one developer to another | |
| Move a card between adjacent working columns | Yes | Yes | Only their own cards |
| Move a card from review to done or return it to review | Yes | Yes | |
| Add a comment | Yes | Yes | Yes |
| Archive, restore or delete an idea or completed task | Yes | Yes | |

Update all clients to 1.1 before using these actions. Older versions cannot read the new journal events. Restore returns an archived card to its original column with its details intact. Deletion requires confirmation and leaves prior journal entries in place.

The columns are **Ideas → Assigned → In progress → In review → Done**. A card created without an assignee starts in **Ideas**. Assigning it for the first time moves it to **Assigned**. Use the buttons inside a card or drag it to an adjacent column to move it through the workflow. Click a card to open it. The title and description are set at creation, and follow-up details go in comments. Search matches the card number, title, description, and assignee. **My tasks** filters the board to cards assigned to the current user.

### Working with tasks in 1.2

Update everyone to 1.2 before blocking tasks or adding checklists. The History tab reconstructs earlier changes from the journal, newest first.

Combine search, My tasks and Blocked with Overdue, Today or This week (Monday through Sunday). Date filters cover open tasks. Search includes checklist items and blocking reasons. Reset clears all filters and search.

Leads, assistants and assignees can block an open task with a reason, unblock it and manage its checklist. Blocked cards stay in their column. The board shows checklist progress. Reduce motion in Settings keeps decorations static and disables dialog transitions and the moving sign-in button.

## Calendar and reminders

The team lead can set a due date in `DD/MM/YYYY` format when creating a task or change it in the card. Tasks with due dates appear on the calendar. **Upcoming events**, next to the wordmark, shows deadlines for your unfinished tasks and any personal or shared reminders you have yet to complete. Today's events have a pale red background. Scroll the list to see more, and click an entry to open the card or the relevant calendar day.

To set a reminder, open **Calendar**, choose a day, then enter a local time and a note. The team lead and assistant can choose a recipient or create a reminder for everyone. Developers can create reminders for themselves. Each user sees their own and shared reminders. When a reminder is due, it appears on the board. Selecting **Done** marks it for the current user only. The recipient can delete a personal reminder, and the creator can delete a shared reminder.

Update the app for everyone sharing a board before using the calendar. This version reads journal entries for deadlines and reminders.

## Collaboration and backups

`board-data/` holds the board journal. Each card or reminder change is published as a separate JSON file. Before writing, the app acquires a file lock, reads new journal entries, and rechecks access and the current state. If someone else has already changed a card, the interface reports a conflict. Open the updated card and try again. Comments are saved independently of other card changes.

Use an active SMB share with working file locks. Offline copies and folders synchronized by a separate file-sync service keep independent copies of the journal. To back up the board, save `users.txt` and all of `board-data/` after everyone closes the app, or take a snapshot on the file server. The server must stay reachable during writes.

A secret login grants access as its owner. Team members with direct write access to `board-data/` can change or delete the journal by hand. Manage shared-folder access through Windows or the file server.

Tests on a local filesystem cover role permissions, board reconstruction, conflicting edits, and four processes saving 64 comments concurrently. To verify your SMB share, run the app from two different computers, add comments to the same card at the same time, and check that both appear after refreshing.

## Building from source

Install Rust 1.89 or newer and run these commands from the repository root.

```sh
cargo build --release --locked
cargo test --locked
```

The executable is written to `target/release` as `kanban-board` on Linux or `kanban-board.exe` on Windows. Copy it to the shared folder to install the app. It looks for `users.txt` and `board-data/` alongside the executable.

To try the Linux build from the repository root, run the following command.

```sh
./target/release/kanban-board
```

On Windows, run `target\release\kanban-board.exe`. Follow the first-run instructions if the user file is missing next to the executable.

Once dependencies have been downloaded, builds can run with `--offline`. The app works with files in the shared folder and does not contact external services.

## Repository structure

- `src/` contains the app and tests.
- `Cargo.toml` and `Cargo.lock` define the build and pin dependencies.
- `third-party/` contains notices and licenses for third-party components.

Git ignores `users.txt`, the shared folder's working files and journals, the `target/` build directory, and the prebuilt `Kanban.exe` and `kanban-linux` at the repository root.

## License

Stolz Kanban is distributed under the [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`).
