# Meridian

A small desktop operating system built directly on the Linux kernel. There is no Ubuntu, Mint, Debian or other
distribution underneath, and no GNOME, KDE, X11, GTK or systemd in the system itself.

AI agents are part of the system: they get tasks, files, apps and a desktop of their own, and you stay in charge.
[OpenClaw](https://github.com/openclaw/openclaw) is the agent framework. It decides what to do next; Meridian gives it a closed room to work in,
asks you for permission and shows you what changed. Agents can use your Claude or ChatGPT subscription. You can follow and control
them from your phone, on a website this computer hosts.

It updates itself and can go back, keeps a timeline if you want one, learns jobs you show it, builds small apps on request,
listens when you hold two keys, encrypts its disk and backs up your files.

Developer tools are installed: Python, Java, Node.js, C and C++, Git, Codex, Firefox and more. Claude Code follows by itself as soon
as the computer is online: it belongs to Anthropic, so Meridian fetches it from there instead of handing it on.

## Get it

Download **`meridian.iso`** from the [newest release](https://github.com/nolancrowley101-bot/meridian/releases/latest). It is about 1 GB and starts on
both BIOS and UEFI computers. The other files there are for computers that already have Meridian and update themselves, and the source of the parts it uses.

You need a 64-bit PC with an Intel or AMD processor and 4 GB of memory (8 GB for Java, Firefox and agents at the same time). It does not run
on phones, a Raspberry Pi or Macs with Apple's own chips.

## Put it on a USB stick

1. Write `meridian.iso` to a stick of 2 GB or more with [balenaEtcher](https://etcher.balena.io). **This erases the stick.** Rufus works too:
   choose "DD image" when it asks. On Linux: `sudo dd if=meridian.iso of=/dev/sdX bs=4M conv=fsync`, with the stick's own name for `sdX`.
2. Turn **Secure Boot off** in the PC's firmware settings. If it runs Windows with BitLocker, have the recovery key ready before you do.
3. Start the PC from the stick. The key for the start menu is often F12, F11, F8 or Esc, right after switching on.
4. Look around. Meridian runs from the stick and changes nothing on the PC's disk. What you save is gone after shutdown.
5. To keep it, search for "Install Meridian" in the launcher. **Installing erases the whole disk you choose**, with everything on it, also Windows.
   There is no installing next to another system. The disk needs at least 8 GB. Afterwards, take the stick out and restart.

This was tested in an emulator, not on real PCs yet. Try it on a spare computer first, and please report what does not work.

## Try it in Hyper-V

Put `meridian.iso` and [`hyper-v/Start-Meridian.ps1`](hyper-v/Start-Meridian.ps1) in the same folder. In that folder, from PowerShell opened as administrator:

```powershell
powershell -ExecutionPolicy Bypass -File .\Start-Meridian.ps1
```

It creates a virtual machine called "Meridian" (generation 2, half of the PC's memory but 4 to 8 GB, a disk that
grows up to 40 GB), opens it, and saves
`Meridian-boot.log` and `Meridian-screen.png` next to the script. It never deletes or changes another machine.
If the picture is wrong, choose "Start Meridian with basic graphics" in the start menu, or try `-Generation 1 -Name Meridian1`.

To set it up by hand instead: generation 2, **Secure Boot off**, 4 GB of memory or more (8 GB for Java, Firefox and agents at the same time), the ISO as a DVD drive that starts first.

**Already have a machine with an older Meridian?** Put the new files next to the script, shut Meridian down, and run:

```powershell
powershell -ExecutionPolicy Bypass -File .\Start-Meridian.ps1 -Upgrade
```

That puts the new disc in. In Meridian, search for "Install Meridian", choose the disk, then "Update, Keep My Files". An installed
0.2.0 or newer gets new versions by itself and needs no disc.

The machine is on Hyper-V's own network, which only the PC can see. To open its agent website from a phone at home, add `-Lan`, for a
new or an existing machine. It uses Hyper-V's external switch, or makes one, which interrupts the PC's network for a few seconds.
Without `-Lan`, choose Everywhere in Meridian instead.

Started from the disc, nothing is kept after shutdown, and everything you save or install takes up memory. Search for "Install Meridian" in the launcher to install it.
The disc can stay in: once the disk has the same version, the start menu picks the disk by itself.
The disk needs at least 8 GB. **Installing erases the whole disk you choose.** Use a virtual machine or a spare computer.

## Agents

Press **Super+A**, or type a request into the launcher (Ctrl+Space), or right-click a file and choose "Give to an Agent".

**Ask Your Agent** is in every right-click menu, and on Super+Space. It takes a picture of the screen, shows it to you, and sends it with your
question. You can send only the window, or no picture. Apps from outside Meridian draw their own menus, so there the entry appears right below the app's menu.
The same works in Terminal: `agent "tidy up my Downloads folder"` (`agent help` lists the rest).

OpenClaw starts when you open Agents. That takes about 20 seconds and around 1 GB of memory. It stops after 15 minutes
without work, unless it has schedules or chat apps to look after.

**Choose a model** in Settings, Agents:

- **Claude subscription.** "Sign In" opens Claude Code's own sign-in in Terminal and your browser. OpenClaw then runs Claude Code, exactly
  as Anthropic publishes it, for each step, and your plan's limits apply. Anthropic decides what a plan covers and
  [may change it](https://code.claude.com/docs/en/legal-and-compliance).
- **ChatGPT subscription.** The same with Codex. If the browser does not come up, "With a Code" signs in from another device;
  that has to be allowed in ChatGPT's security settings.
- **Claude with an API key.** Paste a key from platform.claude.com. The model it starts with, Claude Opus 5.6, needs an account that allows
  requests to be kept for 30 days; choose another one if yours does not. When a request is declined by a safety check,
  Anthropic's service may answer it with another Claude model (the `fallbacks` option).
- **Another service.** Any service that offers the OpenAI chat format.
- **On my own computers.** Ollama, LM Studio, llama.cpp or vLLM. "Find Models" looks on this computer and on the PC that runs the virtual
  machine. For Ollama on that Windows PC, set `OLLAMA_HOST` to `0.0.0.0` so the virtual machine can reach it (this also
  opens it to your local network, so let Windows Firewall allow private networks only), and set `OLLAMA_CONTEXT_LENGTH`
  to at least `32000`, because its normal limit is too small for agents. Pick a model that can use tools.

With a subscription, Meridian does not read the login. Claude Code or Codex reads it inside OpenClaw's closed room, where agents'
own commands and files cannot reach it. Their own tools for commands and files are switched off; everything goes through Meridian's.

**What keeps you in charge**

- Every task runs in a closed room: its own processes, files, network and desktop. It cannot reach your screen, clipboard,
  passwords, keys, hidden settings or other agents.
- It works on a copy of your files. You see every change and choose what to keep.
- Its programs have no internet unless you turn it on. It can ask to read a web page, and asks you before contacting a new site.
- It asks before it installs software, opens something on your desktop or uses added tools. "Ask before anything" and "Don't ask" are choices too.
- Limits on steps and spending. Every step is listed and can be opened.
- **Super+Escape stops all agents at once**, even from the lock screen or if the agent service hangs.

An AI model can still be wrong or be misled by something it reads. What it looks at is sent to the service you chose.
Look at changes before you keep them.

**Teams.** For a large job, choose "A Team" when you give the task. One agent plans and puts cards on a board, several others work on them
at the same time in one shared folder. You can watch, move cards, add your own or have one done again, also from the phone. A team
uses several times as much of your AI plan as one agent.

**Teach by showing.** Choose "Teach by Showing" in the Agents app and do a job once, saying what matters if you like. Your agent turns it into a
written lesson that you can read and change, and repeats it by hand or at set times. It works with its own tools on its own desktop, so
it does not have your browser's sign-ins.

**Apps on request.** Describe a small app under "Apps" in the Agents app. Your agent writes it, tries it out, and it lands in the launcher and dock. It
runs in a closed room of its own: no files except the ones you give it, and no internet unless you allow an address.

**Talk to it.** Hold **Super+V** and speak. What you say is turned into text on this computer, not by a service, and you see it before it is sent.

**Timeline.** "The notes I had open on Tuesday" finds them again. It is off until you turn it on in Settings, Agents. It keeps what windows
were open and the text in them on this computer only, and leaves out private windows, password fields and the apps you name.

**Helpers and schedules.** An agent can split its work among helpers, which share its room. You can also ask for something
at a set time, such as "every morning at 8, summarize my notes". You approve each new schedule once. When it is due, it shows
up as a task of its own, with the same rules.

**The rest of OpenClaw.** Type `openclaw` in Terminal for its own commands: `openclaw status`, `openclaw cron list`,
`openclaw skills list`, `openclaw channels add`. Its settings are in `/data/agents/openclaw/openclaw.json`, which
`openclaw config` edits. Meridian writes its own part of that file at each start: the model, the allowed tools, and the
switches that stop OpenClaw from running anything outside Meridian's rooms. OpenClaw's own tools for commands, files and
browsers are off, because Meridian's take their place. Plugins you add to OpenClaw run as part of it, so they can use its
AI key. Add only ones you trust.

**Tools from others.** Settings, Agents, More tools adds MCP servers. A command runs in a room of its own; an address is contacted over HTTPS.

**Agents from others.** Claude Code or any program that speaks MCP can use Meridian's tools, with the same rooms,
questions and review: its server command is `meridian mcp`, or `/run/meridian mcp` for programs installed through Software.
Its work shows up in the Agents app.

## Agents on your phone

Settings, Phone (or the last step of the setup) turns on a website that this computer hosts itself. Choose who can open it:

| Choice | Who can open it |
|---|---|
| Nowhere | Nobody. The website is off. This is the default |
| This Network | Phones in the same home network, at `http://<address of this computer>:8765` |
| Everywhere | Phones in any place, through a free Cloudflare tunnel that needs no account and no router settings |

Scan the code on the screen with the phone's camera to connect it. Then you can start tasks and send photos, read along, answer questions and
permissions, stop agents, keep or discard their changes, and see and use an agent's screen. It also sends files to the computer and
fetches the ones you choose there, shares the clipboard, takes spoken tasks, and gets notifications (they need Everywhere, because
phones only allow them for pages with a certificate). The phone controls agents and their desktops, not your own desktop, and it cannot change settings, read keys or connect other phones.

How it is protected:

- Whoever opens the address without a connected phone sees an empty page. A code works once, and only while it is on the screen.
- Each phone has its own key. Everything it sends and gets is encrypted with it, also on a home network. Settings, Phone removes a phone at once.
- The page itself comes over the home network without a certificate, or through Cloudflare. Someone who controls that network, or Cloudflare,
  could change the page on its way. In a network you do not trust, choose Nowhere.
- The tunnel is [`cloudflared`](https://github.com/cloudflare/cloudflared). It runs in a closed room that has nothing of yours in it, and only while you choose Everywhere.
  Cloudflare's terms apply, it promises no uptime for these free tunnels, and **the address is a new one after each restart**. The menu on the
  phone's page shows the current one while you are at home.

The port is the preference `web.port`.

## Updates, snapshots, encryption and backups

**Updates.** Meridian looks for a new version once a day; Settings, Updates & Undo shows what is new and prepares it while you work. The new
version sits next to the old one and is tried once. If its desktop does not come up, the next start uses the old one again.
Updates come from this repository's releases, over an encrypted connection, and every file is checked against the list in the release. So
whoever controls the GitHub account controls the updates: protect it with two-factor sign-in. The AI tools come from their makers.

**Snapshots** of files, settings and programs are kept every day, before updates and before an agent's changes are kept. Look inside one, or
go back to it. They are on the same disk, so they are not a backup.

**Encryption** is a choice while installing. The disk then opens with a password at the start, or with a recovery key you get once. Without
either, nobody can read it, and nobody can help you. An installed disk cannot be encrypted later. The start files are not
protected against somebody who can change the disk and give it back to you. Bluetooth keyboards do not work on that first screen.

**Backups** are off until you choose a place in Settings, Backups: a USB drive, or a shared folder on a Windows PC, a Mac or a network drive. Your
files are copied there once a day as ordinary files. What you changed or deleted stays in a folder "Older" for 30 days. Anybody who has the
drive can read them, unless you let Meridian erase and encrypt the drive. "Put Everything Back" returns it all, also on a new computer.
Passwords, keys and what agents remember are not copied.

**Drives.** USB sticks and cards open by themselves and appear in Files (FAT, exFAT, NTFS, ext4, Btrfs and LUKS). Click the arrow before pulling one out. Agents do not see them.

## Developer tools

In Terminal, or in Developer Shell (Super+Shift+T), which has bash and the full versions of the usual commands:

| For | Installed |
|---|---|
| AI | Claude Code, Codex |
| Python | Python 3.14, pip, uv |
| Java | OpenJDK 25, Maven |
| JavaScript | Node.js, npm |
| C and C++ | GCC, G++, Make, CMake, Ninja, GDB, strace |
| Projects | Git, Git LFS, GitHub CLI, OpenSSH, GnuPG |
| Text and data | nano, Vim, tmux, jq, ripgrep, fd, SQLite, ShellCheck |
| Web | Firefox ESR, curl, wget |

Software, or `pkg add`, has more, such as Go, Rust, PHP and Gradle. The tools are one read-only file, `devtools.img`; what you add
lies on top of it. `pip install`, `npm install -g` and `uv` put things in your home folder.

Claude Code and Codex have their own terms. Codex is open source and on the disc. Claude Code is not, and only Anthropic may hand it out:
Meridian downloads it (about 155 MB) from where Anthropic publishes it, checks it against a checksum, and keeps it on the disk, or in memory when it runs
from a stick. `claude` in Terminal shows how far it is. With automatic updates off, that waits until you use it. Neither updates itself here; new versions of Meridian bring new ones.

## What was written for Meridian

About 12,000 lines of Rust in `src/`, with outside libraries for two things: `libc`, the bindings for system calls, and `rustls` with its
`aws-lc-rs`, which encrypt connections. Those are a deliberate exception: home-made encryption is not safe. The phone's page in `src/agent/web/`
has to bring its own ChaCha20-Poly1305 (RFC 8439), because browsers keep theirs from pages without a certificate; the tests check it against others.

| Part | Where | What it does |
|---|---|---|
| First process | `src/init.rs` | Mounts, devices, network, services, sessions, passwords, installer jobs, shutdown |
| Window server | `src/server/` | Speaks Wayland, drives the screen and input devices, moves, snaps and tiles windows |
| Desktop | `src/server/shell.rs` | Menu bar, dock or taskbar, launcher, control center, overview, lock screen |
| Graphics | `src/gfx/` | Shapes, shadows, blur, TrueType text, PNG, QR codes, five icon sets, wallpapers. Everything is drawn by the processor |
| Agents | `src/agent/` | The agent service, closed rooms, permissions, file review, tools, MCP and the `agent` command |
| Agents on the phone | `src/agent/web.rs`, `src/agent/web/` | The web server, and the page it serves |
| OpenClaw's side | `openclaw/plugin/` | A small plugin that hands every action to the agent service |
| Updates and snapshots | `src/update.rs`, `src/snaps.rs` | Two versions side by side, trying a new one once, Btrfs snapshots |
| Encryption, drives, backups | `src/crypt.rs`, `src/drives.rs`, `src/backup.rs` | Opens the disk at the start, notices drives, copies files and puts them back |
| Real hardware | `src/drivers.rs`, `src/services.rs`, `src/dbus.rs` | Finds drivers, and runs Wi-Fi, Bluetooth, sound and sleep |
| App toolkit | `src/client/` | The controls every built-in app uses |
| Apps | `src/apps/` | Agents, Files, Terminal, Editor, Photos, Calculator, Activity, Software, Settings, Welcome, Installer |
| Linux apps | `src/linux.rs`, `rootfs/usr/bin/pkg` | Runs Alpine Linux programs in their own separate tree, `/linux` |

## What was not

- The **Linux kernel** 6.18.71, compiled from kernel.org source with the options in `kernel/meridian.config`
- **BusyBox** (command-line tools), **e2fsprogs** and **btrfs-progs** (format and check disks), **cryptsetup** (disk encryption), **musl** (C library), **GRUB** (starts the kernel)
- For real computers: **wpa_supplicant**, **BlueZ**, **D-Bus**, **PipeWire** and WirePlumber, and the firmware files that makers publish for Linux (only those whose makers allow handing them on). Speech is understood by **whisper.cpp**
- **OpenClaw** 2026.12.22, the agent framework, with the **Node.js** 26 it runs on and its libraries. They are in one read-only
  file, `openclaw.img`, with their licences inside under `/licenses`. Exact versions and checksums are in `openclaw/package-lock.json`
- The **developer tools**: packages of [Alpine Linux](https://alpinelinux.org) 3.25, in a tree of their own that Meridian does not need
  to run, with Codex from npm and Cloudflare's `cloudflared`. Claude Code is fetched by each computer. The list is in `devtools/packages`, the versions of the two in `devtools/package-lock.json`
- The **Inter** and **JetBrains Mono** fonts, and the US keyboard map text
- Alpine's `apk` tool, its signing keys and the list of web certificate authorities, used for optional extra software and for the Node.js in `openclaw.img`

Every release has the licence texts of all these parts (`licences.tar.xz`), the source archives of the programs compiled here, and
`SOURCES.md`, which says where the source of the others is.

## Make it yours

Settings, Layout & Dock has six layouts to start from: Meridian, Taskbar, Classic, Side panel, Tiling and Focus. Then change
any part: where the dock sits, how it looks, what is on it, window titles in the bar, hiding, the menu bar, the clock, the
launcher. Save the result as a layout of your own and switch back to it any time. Widgets & Corners puts a clock, system
load or your agents on the desktop, and makes the screen's corners do something. Windows has the buttons' side and look, rounding, focus,
snapping, and five ways to tile.

There are five icon sets, all drawn for Meridian: Meridian, Round, Outline, Glass and Pixel. Pick one in the setup or in Settings, Appearance.

Settings, Shortcuts lists all 63 shortcuts. Click one and press other keys to change it. "Your own" adds shortcuts that open an app, run
a command, give an agent a task or switch the layout. Super+/ shows them all.

Every preference is a line in `~/.config/meridian.conf`, applied as soon as the file is saved. For example:

```
accent = #1fa971
bind.terminal = super+enter
hotkey.1 = super+shift+b exec linux-run firefox --private-window
```

## Known limits

- Agents have no web search of their own; they can read pages, or use a search tool you add. Files at the top of your home folder whose names start with a dot are left out.
- Agents were tested with a stand-in for the AI services, in QEMU. They have not been used with a real key or a real subscription yet.
- The website was tested with a phone-sized browser and a stand-in for the tunnel, not yet with a real phone or a real tunnel.
- Connecting OpenClaw to chat apps is possible but was not tried. OpenClaw is updated only with a new version of Meridian.
- **Wi-Fi, Bluetooth, sound and sleep were never tried on a real computer**, only with stand-ins in QEMU. A virtual machine does not have most of them. No printing.
- Teaching, apps on request and teams were tested with the stand-in for the AI services, too.
- No graphics acceleration, so video, 3D and very large screens will be slow. One screen at a time.
- US keyboard layout and English only. Pictures in PNG only.
- No dragging files between apps, no screen reader support.
- Older X11-only programs will not run, and neither do windows made with Java's Swing or AWT; Wayland programs do. Firefox, Mousepad and Foot were tried. Apps marked "untested" in Software were not.
- Ready-made programs built for Ubuntu and similar systems often do not run, because Alpine Linux uses another C library. Their source, or a package from Software, does.
- Secure Boot must be off. There is one user account.
- This is a young system that nobody else has reviewed for security. Do not keep anything important on it.

## Build it

On Ubuntu 24.04 with Rust installed (`rustup target add x86_64-unknown-linux-musl`):

```bash
sudo apt install build-essential bc bison flex libelf-dev libssl-dev musl-tools cpio zstd curl xorriso mtools grub-common grub-pc-bin grub-efi-amd64-bin squashfs-tools npm
```

```bash
sudo env "PATH=$PATH" ./build.sh
```

This downloads the kernel, BusyBox, e2fsprogs, OpenClaw, Node.js and the developer tools, checks them against recorded checksums or signatures, and writes `build/meridian.iso`.
It needs administrator rights to pack the developer tools and OpenClaw, which it starts once so that the image can carry its compiled code.
`./build.sh --fast` rebuilds only Meridian's own code and the image.

## Test it

```bash
cargo test --release
```

```bash
sudo python3 tests/agents.py /usr/local/bin/meridian
```

The second one needs a copy of the built program at that path, and `build/openclaw` and `build/devtools` from a full build. It runs the agent service against `tests/brain.py`, which plays the AI service, and includes attempts to break out.
`tests/vm_agents.py` repeats the important parts on the disc image, `tests/room.py` checks the closed rooms.

`tests/vm.py` starts an image in QEMU and drives it with mouse and keyboard commands; its first lines list them.
