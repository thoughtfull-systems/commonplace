# Commonplace CLI

Run `commonplace --help` for the command list. Use a note ID or its
`commonplace:note/ID` URI anywhere a command expects a note. Commands that
change a note print its URI, so the result can go straight into a shell variable.

## From capture to project

```sh
garden=$(commonplace capture 'Plan the winter garden')
topic=$(commonplace create memo 'Gardening')
commonplace link "$topic" "$garden"
commonplace inbox
commonplace convert "$garden" task
commonplace execute
commonplace convert "$garden" project
commonplace plan
order=$(commonplace create task 'Order seeds' --project "$garden")
sow=$(commonplace create task 'Sow seeds' --project "$garden")
commonplace wait "$sow" --blocked-by "$order"
commonplace list --project "$garden"
commonplace print "$sow"
commonplace complete "$order"
commonplace backlinks "$garden"
```

`capture` always saves a memo in this device’s default space and puts it in
Inbox. To keep it as a memo, use `process ID`. To make it a task or project,
use `convert ID task` or `convert ID project`. Conversion clears Inbox and
keeps the original ID, Markdown and incoming links. You can also promote a task
to a project. A task serving as a prerequisite must be released with
`unwait` on each dependent note before promotion.

Use `create memo`, `create task` or `create project` for items that should skip
Inbox. Add any existing note to Inbox with `requeue ID`. Use `queue ID` and
`unqueue ID` for the separate planning queue.

## Work and dates

Use these fields on `create`, `convert` or `update` for tasks and projects.
Pass `-` as the value of an optional field to clear it.

| Option | Effect |
| --- | --- |
| `--project ID` | Assign a task to a project. Use `--project -` to detach it. |
| `--status active\|someday\|maybe` | Choose its GTD list. This field is required, with a default of active. |
| `--scheduled-on YYYY-MM-DD` | Keep the item out of Execute until this date. |
| `--due-on YYYY-MM-DD` | Record a deadline. |
| `--waiting-for TEXT` | Wait for an external event. Equivalent to `wait ID REASON`. |
| `--blocked-by ID` | Wait on one task. Equivalent to `wait ID --blocked-by TASK`. |

Each wait replaces the previous wait. Use `unwait ID` to clear either kind.
Completing a prerequisite lifts the block. Reopening it reinstates the block.
Use `complete ID` and `reopen ID` on tasks and projects. Finishing the last
task keeps the project open until you complete it yourself.

```sh
commonplace update "$sow" --scheduled-on 2027-02-01 --due-on 2027-02-07
commonplace execute --today 2027-02-01
commonplace review
commonplace update "$sow" --scheduled-on - --due-on -
commonplace reorder "$sow" up
```

`execute` shows available standalone tasks and projects with an available
next action. Project tasks appear individually once scheduled or due. Each
task uses its own dates and status. `plan` shows the planning queue and
active projects with no next action. `review` groups work for GTD review,
including upcoming dates and waits.

## Find and read notes

`list`, `search`, `inbox`, `execute`, `plan`, `review` and `backlinks ID` accept
optional word prefixes. Combine them with `--kind memo|task|project`,
`--space ID`, `--project ID` or `--backlinks ID`. Use `--today YYYY-MM-DD` to
evaluate a view as of a date without changing any stored date. Use
`list --view trash` to see deleted items. Other views are `all`, `inbox`,
`execute`, `plan` and `review`.

- `list --project ID` shows tasks in project order. To change that order, use
  `reorder TASK up` or `reorder TASK down`.
- `link FROM TO` appends `[[ID]]` to the source Markdown unless it already
  links to the target. Use `links ID` for outgoing URIs and `backlinks ID`
  for notes that reference this one. Edit the Markdown to remove a link.
- `show ID` prints the exact Markdown. `print ID` adds the project brief when
  the note is a project task. `open ID` opens it in the desktop app.

## Spaces and groups

`spaces` marks the default space with a star. Use `create-space NAME` to
create another space and `default SPACE` to change the device default.
A task created with `--project ID` always starts in the project’s space.
To assign an existing task to a project in a different space, detach it
from any current project and move it to the destination first.

- `move ID SPACE` keeps the ID. Moving a project moves all of its tasks,
  including completed ones. A note connected only by Markdown stays put.
- `copy ID` creates a new note in the same space. A copied project has fresh,
  incomplete tasks. Markdown links still point to the original targets.
- `archive ID` and `trash ID` include a project’s tasks. `unarchive ID` and
  `restore ID` leave independently archived or trashed tasks alone. Archived
  notes remain searchable.

## Scripting

Use `--json` before the command to get structured results. For example,
`commonplace --json get "$sow"` returns the note with its body and version.
Lists return a `notes` array. Review rows include a `section`. For a project
task, `--json print` adds the project note under `project-brief`.

Use `-` for the text of `capture`, `create` or `edit` to read Markdown from
stdin, including trailing newlines. On `create` and list commands, `--`
ends option parsing. With `edit ID --expected HASH -`, the command fails
if a newer local edit changed the body. See the [local API](api.md) for a
guarded editing example and response fields.

The CLI connects to the local desktop or headless instance, starting one if
needed. Set `COMMONPLACE_HOME` to isolate another library. To run the
command-line workflow test against a built executable in a disposable home,
use `python3 tests/follow_through.py target/debug/commonplace`.
