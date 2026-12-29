# How to write an app for Meridian

An app is a folder with `main.py` (Python 3, standard library only) and, if you like, more modules and PNG pictures. It
looks like the rest of Meridian because Meridian draws it; your code only says what is in the window.

```python
import meridian as ui

state = ui.store({"items": []})          # saved by itself, there again next time

def view():                               # runs again after everything the user does
    with ui.row():
        new = ui.field("Add an item")
        if (ui.button("Add", primary=True) or ui.entered("Add an item")) and new.strip():
            state["items"].append({"name": new.strip(), "done": False}); ui.put("Add an item", "")
    if not state["items"]: ui.text("Nothing on the list yet.", dim=True)
    for i, it in enumerate(state["items"]):
        with ui.row():
            it["done"] = ui.check(it["name"], it["done"], key=f"done {i}")
            if ui.button("Remove", key=f"remove {i}"): state["items"].pop(i); break

ui.run(view)
```

`view` must be quick, and is called several times: change things only inside an `if` that belongs to something the user did.
Widgets with the same label need a `key`. After changing a list while going through it, `break`.

**Text**: `heading(s)`, `text(s, size=14, bold, dim, color, align="center", mono)`, `divider()`, `space(h)`
**Input**, each returns its current value: `field(label, value, hint, secret)`, `area(label, value, rows)`,
`check(label, value)`, `toggle(label, value)`, `slider(label, value, lo, hi, step)`, `select(label, options, value)`,
`tabs(options)`. `put(key, value)` changes one, `entered(key)` tells of Enter in a field.
**Buttons**, true when pressed: `button(label, primary, danger, icon)`, `link(label, url)` opens a web page for the user
**Showing**: `progress(0..1, label)`, `table(rows, header)` returns the number of a clicked row, `image(file or bytes, height)`,
`chart(numbers or {"name": numbers}, labels, kind="line"|"bar"|"pie", height)`
**Arranging**: `with row():` side by side, `with col(weight):` columns in a row, `with card(title):` a box
**Files**: apps cannot see the user's files. `open_file("Open…", types=["csv"])` is a button; when the user has picked one it
returns a File with `.name`, `.text`, `.data`. `save_file("Export…", "list.csv", data)` is a button that saves.
Files the app writes itself in `~` are its own and stay.
**Time**: `if every(1): …` is true once a second. **Other**: `notify(title, text)`, `copy(text)`, `size()` of the window
**Slow work**: `background(function, key, every=None)` returns the last result, None at first. `fetch(url, every=600)` does this
for a web address and gives text; it needs the internet permission.
**Games and drawings**: `c = canvas(400, 300)`, then `c.rect(x, y, w, h, color, radius)`, `c.frame(…)`, `c.circle(x, y, r, color)`,
`c.line(x1, y1, x2, y2, color, width)`, `c.lines(points)`, `c.shape(points)`, `c.text(x, y, s, size, color, align)`. `c.click`,
`c.drag` and `c.release` are `(x, y)` or None. `ui.key()` is the key just pressed ("left", "space", "a") or None. Game loop:
`if ui.every(0.1): step()`.
**Colors**: text, dim, accent, danger, good, warn, card, line, bg, or "#rrggbb". The user may have a light or dark theme, so
prefer names.

`print` goes to a log, not to the window. If the app stops with an error, the window shows it.

## Making one

1. Write it in a new folder, for example `/tmp/shopping/main.py`. Keep it small and finished: sensible words, something to
   see when there is nothing yet, no placeholders.
2. Try it: `open_app` with app "made" and the folder as argument, then `see_screen` and `use_screen`. Use each part once,
   look at a picture of it, and fix what is wrong. After changing the code, press ctrl+r in the window.
3. `install_app`. The user is asked, and then has it in the dock and the launcher. To change an app that is already there, look
   at its code in `/run/apps/<id>/`, copy it to a new folder, change it there, and install it under the same name.
