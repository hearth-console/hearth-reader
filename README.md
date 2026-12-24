<div align="center">

# Hearth Reader

**Your comics, manga and webtoons, on a television or in your hands.**

Pick up a controller or touch the screen, choose something, read.

[What it does](#what-it-does) · [Project status](#project-status) · [Use it](#use-it) · [Build](#build)

<img src="docs/images/pages.jpg" width="860" alt="Two pages of the comic Pepper&Carrot side by side, over the whole screen">

</div>

Hearth Reader opens what you already have: the comics on a USB drive, and the library of a [Komga](https://komga.org) or [Kavita](https://www.kavitareader.com) server, or of any other with an [OPDS](https://opds.io) catalogue.

It is made for [Hearth](https://github.com/hearth-console/hearth), a console system for the PC, and also runs on its own on Linux.

> [!IMPORTANT]
> Hearth Reader is in development, and **there is nothing to download yet**. The only way to get it is to [build it from source](#build).

## What it does

- **Plug in a drive and read.** Series and volumes are recognised from their file names, with no server or network.
- **Your whole server.** Every library of a Komga or Kavita server is there, and your page follows you between your devices. An OPDS catalogue cannot be told your page, which stays on this one.
- **On a train too.** Keep a series or a book of a server on the device, read it without a connection, and the server learns your page when it is back.
- **Each kind as it is meant to be read.** One page or two side by side, from left to right or from right to left, or one long strip. It is chosen for you where the book tells, and remembered for each series.
- **Close enough to read.** Enlarge a page with the triggers, and the next button goes from one part of it to the next.
- **A controller or a finger.** Either is enough for everything, and no gesture on a page closes the book.
- **English and French.**

<img src="docs/images/series.jpg" alt="The page of a series: its cover, a button to continue the first volume, and the covers of the volumes">

## Project status

| Stage | What |
|---|---|
| **Works today** | CBZ files on drives, Komga, Kavita, OPDS catalogues, search, reading a server's books without a connection |
| **Next** | CBR and CB7 files, installing it from Hearth |

It is tested on computers without a graphics card, and has not been tried on a real television or tablet yet.

## Use it

| Button | Everywhere | In a book |
|---|---|---|
| Directions | Move | Turn the pages, or move in an enlarged one |
| A | Open | Go on |
| L1, R1 | Move by three lines | Go back, go on |
| L2, R2 | | Make smaller or larger |
| Y | Mark a book as read | Show the controls |
| Menu | Show what can be done with a book | |
| B | Go back | Leave the book |

With a finger, touch the sides of a page or swipe to turn it, pinch to enlarge it, and touch its middle for the controls. Hold a book for what can be done with it. On a keyboard, use the arrows, Enter and Escape.

A series on a drive is a directory with its name, or files that share it:

```
Series/Series T01.cbz
Series/Series Chapter 12.5.cbz
Series v03 - Title.cbz
```

## Build

It needs Rust, Qt 6.8 with its Linguist tools, libclang, and the development files of OpenGL and libudev.

```sh
cargo run              # open the application
cargo run -- comics    # read this directory in the place of the drives
```

Before changing the code, read the [working rules](AGENTS.md).

## Licence

Hearth Reader is free software under the [GPL-3.0-or-later](LICENSE). Third-party parts keep their own licences, recorded in [REUSE.toml](REUSE.toml). The pictures show Pepper&Carrot by David Revoy, [credited here](docs/images/README.md).

Hearth Reader comes without comics, and is not affiliated with Komga or Kavita.
