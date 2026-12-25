# The screen

What the main screen shows and how it behaves. **Owner** means the project's owner decided it or agreed to it, on 2026-12-24. **Default** means it was chosen while building the screen and stands until the owner says otherwise.

`crates/screen` is the screen. It takes plain data and reports what the user wants, and [data.rs](../crates/screen/src/data.rs) has both. It never adds up what a selection frees, never works out a step, and can't remove a file.

## What you see

| Choice | By |
|---|---|
| An exact ring shows each share of the disk, with the bubbles inside it next to their slice. Opening something turns its slice into the whole ring, and going back reverses it. | Owner |
| Free space is the empty part of the ring, with its number written there. It is not a bubble. | Owner |
| What couldn't be read, or what the file system uses, has a striped slice, a bubble that looks empty, and its own row in the list. Opening it explains it, and names what else there is to know about the scan, and then the folders. Nothing in it can be selected. The screen works its size out itself, as what is left of the disk. | Default |
| If the files and the free space add up to more than the size of the disk, the note about the scan says so, and by how much. Percentages stay shares of the disk, and only the slices get a bit too small. | Default |
| For a scan of one folder, the ring is that folder, and percentages are shares of it. Nothing says what else is on the disk, but the free space at the top is still that of the disk. Folders in it that couldn't be read have no size that anybody knows, so the note about the scan leads to them. | Default |
| A bar at the bottom says which scan is on the screen, how far a new one is, and what went wrong. It has a button that starts a scan or stops the one that runs. A problem is shown above that with up to four lines, and several together with up to six, so that the button stays where it is, and the ring and the lists get out of its way. | Default |
| Until there is a scan to show, the window says how far the first one is. It stays empty for the short time in which the app looks for an older one. | Default |
| An opened project has three groups: suggested, your call and build output. Build output is separate because it comes back when you build, but it isn't finished work. Suggested always means the work is done. | Owner |
| Each group says how many parts it has. If the parts under your call have reasons, it also says that these aren't a full list of what the user would lose, because they only say why the app doesn't suggest something. What is in none of the groups is listed below as the rest, which stays. | Default |
| Every part says where it is, after what is known about it. If it has more than four places, the first three are named. | Default |
| A project opened from the bubbles keeps its ring next to the list of its parts. In a window of up to 620 pixels, the list is below the ring. | Owner |
| Large folders that no project, application or cache owns are shown by name in everything else, like large single files. | Owner |
| The path of a large folder or file is shown with it: in every list, once it is open, and in its bubble if that has room. Otherwise it is next to the pointer or the keyboard. | Default |
| A large folder or file starts with the folder it is in, such as `tests/out`, if its own name says little: when another one has the same name, when it is shorter than 5 characters, or when it only has digits. More folders are added until no two names are the same. This is its name everywhere: in its bubble, as the heading, and in the lists. | Default |
| Names, paths and messages from the disk are never cut in a plan. Characters that would hide or reorder text are written as their number, such as `\u{a}` for a line break, and so are those that can't be seen. A name with a space at one of its ends is in quotes. | Default |
| Bubbles compare by area with all others at the same level. If they don't fit, all of them shrink. One smaller than about a pixel is drawn as a dot, and only dots that find no room among thousands of others cover something. | Default |
| Slices thinner than about a pixel are drawn together, a little lighter. | Default |

## The list

| Choice | By |
|---|---|
| A toggle switches between bubbles and a list, and the user picks. It works everywhere, including in an opened project, and switching keeps the selection. | Owner |
| The list view never shows the ring, because both say the same thing. Each row has a small percentage that shows its share of the whole. | Owner |
| Percentages are shares of the disk on the first screen and inside a kind, and shares of the project once it is open. Applications and caches work the same way. | Owner |
| On the first screen the list mixes all kinds, biggest first, with a button for each kind and its share of the disk. | Owner |
| Each row says what it is and where, such as "Project at ~/code/lantern", because a color doesn't say that to everybody and names repeat. What has no single place says which kind it is. Bubbles say it next to the pointer or the keyboard, and to screen readers. | Default |
| The app remembers which view was picked last, also after it is closed. | Owner |
| A list keeps room for two rows in every window, and the actions below it scroll in what is left. The name and the place above it get up to four lines each, or two if the page is lower than 600 pixels. A message gets up to six, or four on such a low page, where the name and the place then get one. | Default |

## Selecting and removing

| Choice | By |
|---|---|
| Nothing is preselected. Suggested parts and parts that grow back have "Select all". Your call doesn't, because each needs a look. | Default |
| A part without an action has no checkbox. Applications have none yet. | Owner |
| Selecting parts shows how much space would be free afterwards, before an action is picked. If that isn't certain, it says "up to". | Owner |
| A branch shows no size, and deleting one promises no space. | Default |
| The app can remove a large folder. An opened one has "Remove the folder", which leads to the same confirmation every time. It is never suggested or preselected, and there is no recovery file for it. The confirmation says so, and names the user's own work in repositories inside it. | Owner |
| When something is in the way of an action, the screen says what, in place of the button. An example is a worktree inside a large folder. | Owner |
| Large single files can only be viewed. | Default |
| Turning off the recovery file counts for that one removal. The next one starts with it on again. | Owner |
| With the recovery file turned off, the list of what can't be undone names each commit, uncommitted change and `.env` file that would be lost. Ignored files that the recovery file doesn't hold are always named. | Owner |
| If there is a command that brings back what the recovery file holds, the result shows it, with a button that copies it. | Default |
| The result says what became of each step: done, left out, didn't work, or not started. It also has the free space from after the last step. If the recovery file couldn't be written, it says what helps, because on a full disk trying again doesn't. | Default |
| While something is being removed, the list goes along with the steps, until the user scrolls away from the current one. | Default |
| The second click of a double click does nothing, whatever is there by then. It was meant for what was there before. A double click on a part selects it once. | Default |
| A click counts if the button goes down and up on the same thing. What that is, is decided when it goes down, because the ring can move in between. | Default |
| When newer data arrives, what is open and selected stays. A plan on the screen is made again, and nothing can be confirmed until that is done. The plan stays only if it comes out the same in everything. Otherwise it is dropped, and the user has to look again. | Default |
| While something is being removed, nothing else can be opened. | Default |

## Moving around

| Choice | By |
|---|---|
| Escape, a click next to the bubbles, a click on the one bubble of an opened unit, and the names at the top go back. The list comes back at the same place, and the keyboard returns to what was open. | Default |
| The ring is one stop for the Tab key. Arrow keys move from bubble to bubble, Page Up and Page Down from kind to kind, and Enter opens. The lists are one stop too, and the Tab key leads to a row that does something, if there is one in view. There, the arrow keys go to every row, also to those that only say something, because a screen reader reads what has the keyboard. Page Up and Page Down move ten rows, because a list mixes all kinds. While something is open, the keyboard is for its parts, and the ring isn't a stop. | Default |
| What has the keyboard always shows it, and is scrolled into view. A row or an action that the user scrolls out of view gives the keyboard to the list, so a key never does something out of sight. The Tab key also stops at an action that isn't possible, because its reason can be out of view too. | Default |
| A click on something that can't use the keyboard, such as a heading or the ring of an opened unit, leaves the keyboard where it was. | Default |
| Whatever has more than fits shows a scrollbar. | Default |
| Every bubble, row and button has a name for screen readers. A plan is an alert dialog for them, and they don't find the page it covers. | Default |
| Bubbles move straight to their new place. Labels fade out and come back at their new size, because text can't be scaled. Newer data moves bubbles too, but fades nothing. | Default |
| With reduced motion, everything is there at once. At rest nothing is drawn. GPUI itself still uses about half a percent of a processor core for any open window on X11. | Default |

## Looks

The fonts are Sofia Sans and Sofia Sans Semi Condensed, under the SIL Open Font License. Other scripts and emoji come from the system's fonts. Text has a contrast of at least 4.5 to 1 with what is behind it, in light and in dark. There are colors for five kinds, and gray for everything else. Some people can't tell all of them apart, so a color never says something that a name doesn't. The smallest window is 560 by 600 pixels. In a low window the ring gets smaller, because the list needs the space more.

## Trying it

`cargo run --example sample` opens the screen on a made-up disk. Removing something there only changes that disk in memory. `cargo run --example sample -- --help` lists the options, the other disks and the keys.

`crates/screen/walk/walk.py OUT` walks through everything with real mouse and keyboard events on a virtual display, and saves pictures in OUT, which has to be a new folder. Its input can only reach that display, and it only writes into OUT. It needs Linux with Xvfb, xauth and Mesa's software Vulkan driver.

## Known limits

- Screen readers aren't told that a scan ended or that something went wrong, because GPUI can't announce a change. The bar at the bottom says it when they get there.
- The very first time the ring is drawn, the window stands still for 0.4 to 0.5 seconds on eight processors, and for 0.6 to 0.7 on four. The software graphics driver of the tests compiles something then, and keeps it. The first emoji and the first shadow take 0.15 to 0.24 seconds each for the same reason, and the app itself runs for less than 10 ms of that. A shadow is around a dark button that has the keyboard, for example.
- After that, the window can still stand still for more than 100 ms, which it should never do. The walk measures this with 1,500 projects, on eight and on four processors, during scans and while the app starts. In 10 of 13 runs it stayed below that. Other programs used the same processors in every run. In all of these pauses the app itself never ran for more than 50 ms. The rest was waiting for a processor, for the software graphics driver, or for the disk.
  - During scans the longest was 198 ms, on four processors. The app ran for 23 of them, was ready without a processor for 40, and waited for something else for 134.
  - While the app started, it was once 2.1 seconds, on four processors. The app ran for 19 ms of them. Nobody saw what it waited for in that run. The likely reason is the disk: with the files of the app and of the driver out of memory and the disk kept busy, it stood still for up to 510 ms with the same 19 ms of its own, and then it was reading its own program from the disk. In the 13 runs, the next longest one at a start was 113 ms.
- Nobody has measured any of this with a real graphics card.

## Not checked

The app and its screen only ran on Linux, on a virtual display with a software graphics driver. On macOS nothing was built or run. Check there:

- that it builds, and that fonts and scripts without glyphs in Sofia Sans look right,
- that VoiceOver reads the bubbles and follows the arrow keys,
- the reduced motion setting, which is only read when the app starts,
- the look on a display with two device pixels per pixel, and how smooth movement is on a real graphics card.
