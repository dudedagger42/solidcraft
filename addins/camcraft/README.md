# CamCraft add-in

Mills a pocket from the open SolidCraft design with CamCraft.

**CamCraft is not part of this and has to be installed separately, version 0.34 or newer.** The add-in
starts the installed `camcraft-cli mcp` as its own child and talks to it over stdin and stdout. CamCraft
plans, checks and writes the G-code; this program adds the workspace, the panels, the face match, the
picture of the toolpath and the clicks before anything is written. It contains no CamCraft code; the
rows, groups and field labels have the names CamCraft's own window uses.

It is an early trial. The add-in protocol is a draft, and the tests use a stand-in for CamCraft.

Where no CamCraft is found, the job panel says so at once, with a button for CamCraft's releases page and
one for the demo, and every step gives the same message.

## A job

The tree on the left shows the job, with the fields of the picked row under it. The line above the tree
says what comes next.

1. **Import part**: the body as a STEP file. SolidCraft cannot write it for the add-in yet: export it and
   type the path.
2. **Machine**: opens a confirm; its button sets CamCraft's `VMC 3-axis`.
3. **Stock and work zero**, then **Tool**.
4. Pick the flat floor of the pocket and press **2D Pocket**. Exactly one face of the part in CamCraft
   must match, or the pick is refused.
5. **Generate**, then **Verify**.
6. **Post**: opens a confirm with the machine, post, work offset and file. It opens only after a Verify
   that CamCraft answered with "ok"; what CamCraft did not check is counted in it.

**CamCraft on this PC** shows which program runs. Without a path it is the `camcraft-cli` where CamCraft's
installer puts it (on Windows `%LOCALAPPDATA%\Programs\camcraft`, then `%ProgramFiles%\camcraft`), started
unasked; PATH is not searched. To use another one, type its path and press **Use this program...**: a
confirm shows the path, and nothing else is started or kept. The add-in keeps the file's SHA-256 with the
yes. When another file is there at the next start, an update of CamCraft included, it is not started and
the confirm asks again. A program that does not answer as CamCraft is ended.

The buttons that carry a confirm out (machine, post, program, an unsaved job that goes) work only for a
click of the person at the computer, not for a script or an agent (`person_only`, `ui@0.3`). Each opened
confirm has a button of its own that cannot be named before it is there. In a SolidCraft without
`person_only` they stay off and the panel says why.

When the design changes, the toolpath leaves the view and Post is off until the part is imported,
generated and verified again.

## Demo

**Demo** on the Actions tab fills the panels with made-up data and shows each state of a job, so the
workspace can be looked at without CamCraft. It is marked "Demo", starts nothing and writes nothing.

## Limits

- The job lives only in CamCraft, and no recovery copy of it is kept. SolidCraft does not stop the add-in
  while the job is not saved and asks before it closes over it. Where nobody can be asked it is lost: a crash
  of SolidCraft, CamCraft or the add-in, a window the system closes (sign-out, shutdown), a graphics failure,
  or a script that quits SolidCraft with `force`. Save it as a `.cc` file. A new start of the add-in cannot
  open an old job yet.
- One unturned part, one box stock, one end mill, one pocket.
- The toolpath is a picture only. Drill cycles and tilted moves are refused, not left out.
- Generate shows in the list of running operations in the view, with an X that stops it. After an hour it is stopped.
- After Stop, CamCraft may need a moment before it takes the next Generate; it says so itself. One
  that does not answer at all is left running with the job in it; Restart CamCraft ends it.

## Build and try

The add-in is a Cargo workspace of its own; SolidCraft's builds do not include it.

    cd addins/camcraft
    cargo build --release
    cargo test

SolidCraft has to be built with `--features addins`. An add-in folder holds `addin.json` and the program
under the name it gives for the platform:

    <add-ins folder>/camcraft/addin.json
    <add-ins folder>/camcraft/icon.png
    <add-ins folder>/camcraft/bin/camcraft-addin.exe

The add-ins folder is `addins` beside SolidCraft's program, or the one `SOLIDCRAFT_ADDINS` names.
Preferences > Add-ins shows what was found. A copy that no installer has recorded runs only with
**Developer add-ins** on and after **Allow this add-in** on its card, once for each folder and each change
of the files. Such a program can do what you can do on the PC.

A build of SolidCraft that comes with the add-in runs it without that switch. In the finished folder,
`cargo xtask add-files <folder>` (in `craft-vendor`) lists its files with their SHA-256 in `addin.json`;
then SolidCraft is built with `SOLIDCRAFT_SHIPPED_ADDINS=camcraft=<SHA-256 of that addin.json>`. Any other
copy, a changed one included, is again one that no installer has recorded.

## Licence

MIT or Apache-2.0, as SolidCraft (`LICENSE-MIT`, `LICENSE-APACHE` in the repository's root).
`icon.png` is CamCraft's own app icon, by The CamCraft contributors, Apache-2.0.
