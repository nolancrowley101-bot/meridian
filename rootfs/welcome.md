# Getting started

Open the launcher     Ctrl + Space, or tap the Super (Windows) key
Open Agents           Super + A
Ask about the screen  Super + Space, or right-click anywhere
Talk to your agent    Hold Super + V and speak
Stop all agents       Super + Escape
Open Terminal         Super + T
Developer Shell       Super + Shift + T
Web browser           Super + B
Open Files            Super + E
Switch windows        Alt + Tab
See every window      Super + W
Snap a window         Super + Left or Right, or drag it to a screen edge
Move from anywhere    Hold Super and drag
Thirds and quarters   Ctrl + Alt + D F G, and U I J K
Tile automatically    Super + Y
Next workspace        Ctrl + Super + Right
Close a window        Super + Q or Alt + F4
Lock                  Super + L
Screenshot            Print Screen
Show all shortcuts    Super + /

Change any of them, or add your own, in Settings, Shortcuts. Settings,
Layout & Dock has six ready layouts, and you can save yours next to them.
Appearance has five icon sets. Everything else can be changed in Settings
too. The same preferences live in one plain file, ~/.config/meridian.conf,
and changes apply as soon as it is saved.

# Agents

Agents do tasks for you: sort files, write, build small programs, use apps.
Connect an AI model in Settings, Agents: your Claude or ChatGPT
subscription, an API key, or a model on your own computer. Then press
Super + A and describe a task, or type it into the launcher. In Terminal:

    agent "summarize the notes in my Documents folder"

They work on a copy of your files, on a desktop of their own. You look at
the changes and choose what to keep.

For a large job, choose A Team: several agents share the work on a board.
Show an agent a job once (Agents, Teach by Showing) and it can repeat it.
Describe a small app (Agents, Apps) and it builds one for your dock.

To control them from your phone, open Settings, Phone, choose who may open
the website, and scan the code with the phone's camera.

Agents run on OpenClaw. Its own commands are there too, for example:

    openclaw cron list

# Developer tools

Python, Java 25, Node.js, C and C++, Git, Claude Code, Codex, Firefox and
more are installed. Use them in Terminal, or in Developer Shell, which has
bash and the full versions of the usual Linux commands:

    python3
    javac Hello.java && java Hello
    claude        (arrives by itself once you are online)
    codex

# More apps

Software installs programs from the Alpine Linux library. In Terminal:

    pkg search editor
    pkg add go
    go version

They live in /linux, separate from the system, so they can never break it.

# Keeping your files safe

Settings, Updates & Undo brings new versions and keeps daily snapshots to
go back to. Settings, Backups copies your files to a USB drive or another
computer every day, once you choose where. USB sticks show up in Files.

# Installing

If you started from a disc or USB stick, nothing is kept after shutdown.
Search for "Install Meridian" in the launcher to put it on a disk.
You can encrypt the disk while installing. Write down the recovery key.
