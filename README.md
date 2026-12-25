# PinExec

Pin programs, scripts, commands, folders, and drives to the Windows 11
taskbar for one-click access.

![Three PinExec buttons on the taskbar](assets/screenshots/taskbar.png)

## Why does this exist?

It all started with Brave, where I have more than one profile and only wanted to
choose, right there on the taskbar, which of them to open. It turned out that I
was not alone, because there is
[an issue in the Brave repo](https://github.com/brave/brave-browser/issues/44920)
where people ask for a taskbar button that always opens the same profile, instead
of whichever one was closed last, and it is still open. So I stopped waiting and
made a little tool that gives every profile its own button.

Then I had another idea. Windows 11 threw out the good old taskbar toolbars, and
people have been trying to bring them back in all sorts of ways ever since, but
it seems that a plain shortcut, pinned to the taskbar, can be a pretty good
substitute, as long as it runs whatever you tell it to, be it a script, a folder
or a whole drive. So PinExec does that too.

I started with just an idea and vibe-coded PinExec in Rust from start to
finish. As far as I can tell, Rust is some kind of JavaScripty C#. Pull
requests are welcome.

## How to use it

![The list of pins in PinExec](assets/screenshots/pins.png)

1. Put `PinExec.exe` somewhere permanent and open it.
2. Click **Add pin** and choose what it should open.
3. Click the pin icon and say yes to Windows.

Renamed a pin or moved `PinExec.exe`? Unpin the button and pin it again. All
other edits just work.

![The editor](assets/screenshots/editor.png)

## For scripts and AI assistants

PinExec can also be changed from the command line, so you can ask your favourite
AI assistant to do it. A pin is given by its name or ID.

| Command | What it does |
| --- | --- |
| `PinExec.exe --list` | Prints all pins as JSON |
| `PinExec.exe --add-argument "My App" --verbose` | Adds an argument |
| `PinExec.exe --remove-argument "My App" --verbose` | Removes it |
| `PinExec.exe --save < pin.json` | Adds or replaces a pin, in the format of `--list` |

In a terminal, add `| more` to see the output, because PinExec is a windowed
program.

## Small print

- Pins are saved as plain text in `%LOCALAPPDATA%\PinExec`.
- To remove PinExec, unpin its buttons, then delete `PinExec.exe`,
  `%LOCALAPPDATA%\PinExec` and
  `%APPDATA%\Microsoft\Windows\Start Menu\Programs\PinExec`.

## Licence

[MIT](LICENSE)
