# What MyGS does

What works today, area by area, and the rules each area follows. What MyGS is for is in the
[product description](PRODUCT_SPEC.md), how it is built in [architecture](ARCHITECTURE.md), and how it looks and
moves in [design](design.md).

## The first open

- On a PC, the first open of MyGS leads through what is left to set up: finish the install, the games it found and a folder
  with more, sign in to the stores, the key for covers, the extras (the RecompGS list and start at login), and connect the other devices. A
  step with nothing to do is not shown, and every step can be skipped.
- The games it found show up to three covers, of games whose cover is there. Games that an earlier MyGS left on this device count
  too, also those of a store that is signed out, and nobody waits for that search. The stores page says how many are waiting for a store's sign-in.
  A connected drive with such games that is no game location has a row of its own: Add makes it one, and only then its games count.
- The covers page tells how to get a free IGDB key and connects it. It is left out when IGDB is connected already, and
  skipping it asks first.
- The RecompGS list is added only when its switch is turned on. The last step connects the other devices, or asks to
  join a group nearby.
- It goes on where it was left, and Settings, About, Set up MyGS opens it again.
- Who has MyGS already does not see it. They get one notification when a part of the install is known to be missing;
  it waits in Notifications until they answer it.
- Nothing is changed before Install is pressed. Without a way to ask for the password, it shows the commands to copy.

## Library

- One library for Steam, Epic Games, GOG, Amazon Games, emulators, recompiled games and your own local games, from
  every device in your group, installed or not.
- One title is one game. Copies in several stores or on several devices are its variants; you choose which one plays.
  An edition or a remaster is a game of its own and stands beside the original.
- Sorts: For you (the default), title, last played, play time and rating. For you puts the game played last first, then
  scores what you played recently and most. Playable first, on by default, keeps ready games ahead of the rest.
  While you look at the Library no game changes its place: it moves when you come back to it, sort or filter, or refresh.
- Filters by source, device, status and play status, with favorites, hidden games, and demos and test versions.
- Covers, backgrounds and logos come from the stores and, if you add a key, from SteamGridDB and IGDB. You can pick others.
- The host keeps a play record for each game: play time, last played, your status and rating.

## Stores

- Steam, Epic Games, GOG and Amazon Games are built in. A store you are not signed in to runs nothing.
- One account per store on each host. Sign-in happens on the host's own screen, through the store's own page or QR code. The next step shows at once, also while the store prepares it; a store that only signs in on its page opens its window by itself. What was typed stays in the form until the store has answered and is wiped then: a rejected password keeps the name, a lost connection keeps both. Only the step that needs the store's support waits for it and then goes on by itself; Epic's QR code and GOG's window need none. A download that is asked for meanwhile shows "Preparing game" at once and starts when the support is there; it says when the connection is gone and can be cancelled. Asked for on a phone or TV, its button reads "Downloading" on the phone and "Starting" on the TV, and the device asks that host again by itself, for about ten minutes; leaving the app or playing a game meanwhile only holds it up. Support that is paused in Downloads reads "Paused" and goes on when it is resumed.
  Session secrets are kept in the desktop's Secret Service.
- MyGS uses each store's own services with your own account and respects what you own. It does not sell anything.
- Steam games run with or without the Steam app open.
- A game that an earlier MyGS downloaded is used again after a new install: Download checks its files and fetches only
  what is missing or changed, whichever account downloaded it. GOG games are fetched again into the same folder. Files
  the game does not come with, such as saves and added mods, stay; a changed file that belongs to the game's build is
  replaced, as by a repair. Epic, GOG and Amazon games are recognised in a games folder named MyGS. A download never goes
  into a game folder with files that MyGS did not put there, and the message says so.
- MyGS finds these games by itself, at start and when a game location changes: in every game location and in its default
  one. In `Games/MyGS` on other connected drives it only counts them, until you add that folder as a game location. Finding only reads. A found game is in the library as not installed
  and marked as found, and Download goes to the folder it is in unless you choose another. Steam and GOG games are listed
  before you sign in to the store; Epic and Amazon games are counted, and named after the sign-in. A download before it says that the sign-in comes first. A game that the
  signed-in account does not have is not listed.
  A TV's game page says Files found for such a game, or Sign in on the host when the sign-in comes first. A GOG game
  keeps Not installed there, as all of it is downloaded again.
- MyGS does not carry what each store needs to work: it downloads this support when you sign in. Pressing the store starts
  the sign-in and the download together, and signing in waits only at the step that needs the support: Steam for its QR code
  and to send a password, Amazon Games to open its page, Epic Games to finish on its page. GOG never waits. The
  download goes ahead of games, goes on after a lost connection or a restart, and shows how far it is. For stores you use,
  a new version is fetched in the background, never while you play, and after an update of MyGS before its restart if
  there is time. A game download that needs it waits for it.
- What a Steam game needs to play without the Steam app comes by itself behind the first Steam game you download with
  MyGS, never while you play, and is tried again later when it fails.
- Games that the Steam app installed are listed and start through it without any of this.

## Downloads and storage

- Downloads run in the host and go on when the window closes. One queue serves every source, and each game has one job.
- Pause, resume, retry, cancel, verify, repair and move, where the store supports them. A download can be started from any device in the group.
- Downloads pause while you play, unless you turn that off. Automatic updates are off by default and run only when the host is idle.
- Downloads go to `~/Games/MyGS/<store or add-on>`, for example `~/Games/MyGS/Steam`, made by the first one. Or pick your
  own game locations, on several disks: they are used as picked. MyGS cleans up what it left behind by itself.
- Uninstall uploads progress first or asks what to do with the saves. It removes only files the store installed and that did not change.

## Playing

- Play shows each step: signing in, requirements, saves, starting. A failure says what happened and offers what fixes it, in place.
- One game at a time on each host. Closing a window or losing a stream does not close the game.
- Start on one device and continue on another, without a restart where the game and the devices allow it.
- Windows games run through Proton. MyGS chooses and updates the version, tries a new one with a backup, and goes back
  if the game does not start. You can pin a version for one game. Each game has its own Windows setup.
- MyNav gives launchers and menus that ignore a controller a cursor and focus, so they can be used from the couch.
- Links of the form `mygs://play?...` start a game directly.

## Progress and saves

- Progress is never silently replaced. MyGS keeps a backup before it changes a side.
- Steam and Epic cloud saves sync before play and after it. A failed upload is kept and tried again.
- When a Steam game's cloud and host saves differ, the newest is kept with a backup of the other. MyGS asks only when the
  host never synced the game and it was started there without the cloud's saves, because the cloud was out of reach or its
  saves could not be fetched: then nothing replaces the cloud's saves before you chose. Such a start says at its steps that the
  cloud saves could not be fetched.
- When two sides changed, the newest is kept with a backup of the other, or you are asked, as the store's rules allow.
- When a host has lost its settings but kept its data, a store game's own Windows setup is used again with the saves in it.
  A Steam game takes only the setup of the signed-in account.
- For a recompiled game, saves of another install can be brought over.

## Streaming

- From any Linux host to a Linux desktop, an Android phone, a tablet or an Android TV.
- Streamscope, the MyGS build of gamescope, captures every game. Frames stay on the graphics card with NVIDIA, AMD and Intel.
- H.264, HEVC and AV1, HDR, high frame rates, and stereo to 7.1 sound. The codec is chosen for both sides.
- Video goes over UDP, with QUIC as the fallback and the encrypted choice. Error correction and bitrate adapt to the link.
- The picture can follow the resolution the game renders, and match the refresh rate of the receiving screen.
- A performance bar, and an overlay to change settings while you play.
- The default sound device of the host is never changed.

## Devices and your group

- A device is alone or in one group. Devices in a group trust each other fully: they share the library, play, downloads and controllers.
- Joining takes one approval and a two-digit check. Any device can leave, and any member can remove another.
- A device is found on the home network, over a VPN such as Tailscale, or through another member that saw it last.
  Members tell each other where they are, so a device that joined through one of them finds the others on any network they share.
- On the home network, a host notices by itself when a device of the group comes on or shuts down. One that loses power shows as offline within 90 seconds.
- A sleeping host can be woken. The owner of a host decides whether others may install or remove games on it.
- The tray icon shows the state of this device: the MyGS cross, with a green dot while a game runs here (also one streamed to another device), or dimmed and struck through while it is offline by choice. It is light on a dark panel and dark on a light one in Plasma and GNOME, and light on every other desktop.

## Controllers

- Xbox and PlayStation controllers and others, by cable and Bluetooth, each as its own player. Controllers are never merged.
- DualSense features (haptics, triggers, touchpad, motion) reach games that support them, also over a stream.
- Rumble, gyro, dead zones, swapped buttons and a layout per game. A live test for each controller.
- The phone can join a running game as a controller, with a physical pad or an on-screen one you can edit.

## Phone and TV apps

- The first time you open the phone app it looks for your group or a device nearby to connect to, and shows where to get MyGS when it finds none.
  You can skip it, and it does not come back. An app you already used does not show it.
- The phone app works upright and sideways. A game always plays sideways.
- In the phone app, Settings › About › Privacy opens the privacy page in the browser.
- MyGS TV is an app for Android TV. MyGS Launcher is the same app as the TV's home screen, with your apps and inputs above your games. Holding Menu on the remote opens Android's settings.
  When a selected button goes away by itself, as Play does while its host is offline, the selection stays on the page and returns to the button with it.
  Where Android has no page to choose a screensaver, as on Google TV, MyGS Launcher starts its own after a time without input, set in Settings › Home. Any button ends it and does nothing else.
  The screensaver dims after 5 minutes and is black after 10, with only the clock. With OLED mode the clock then moves slowly across the screen from its centre, turns where its text touches an edge, and now and then goes right into a corner.
- The first time a TV app opens it welcomes you, then shows the groups and devices nearby beside the code to download MyGS.
  Connecting is recommended, not required: MyGS Launcher can skip it at once, MyGS TV after 5 seconds, and a device can be added later in Devices.
  MyGS Launcher then offers four of its settings: the Home button, the screensaver, OLED mode and turning the TV off. Every step can be skipped, and an update never shows them.
- All three can update themselves, from a host of the group or from the public releases, whichever has the newer version.
  They look shortly after you open them, when you come back to them and while they stay open, at most every three hours (half an hour after a break) and never
  during a game, and when you ask in Settings › About. "Check for updates" turns off only the looking by itself.
- A new version shows as one notification, again a day later while it waits, a mark on Downloads, a card at the top of Downloads with
  "Update now", and in Settings › About. What was found is kept, so it is there again at the next start. Nothing downloads before you
  press, and Android asks you before it installs anything.
  From Android 12, MyGS Launcher as the Home app is in front again afterwards, unless you left it meanwhile.
- An update is accepted only from this project's own releases, with the listed checksum, signed as the installed app and newer
  than it. Someone who runs a pre-release is offered the next one; everyone else only full releases.

## Updates of the desktop app

- MyGS looks for its own new version shortly after it opens, when its window comes back to the front and while it stays open:
  at most every three hours (half an hour when you come back), never while a game is played or streamed. Settings turns that off; Settings › About looks at any time.
- A new version shows as one notice, again a day later while it waits, as a count on Downloads, at the top of Downloads and in Settings › About. Nothing installs
  before you press Update.
- The update comes the way MyGS was installed: the AppImage and the tar are replaced in place, and the RPM, deb and Arch package
  are installed by the system's package manager, for which the system asks for your password. A package from elsewhere and a
  build of your own open the release's page.
- In the Flatpak, Flatpak looks for the update where MyGS was installed from, every half hour while MyGS is open, and downloads and
  installs it when you press Update. The desktop asks you the first time. An update that Flatpak does not let an app install, such as one that needs
  new permissions, opens MyGS's page in the software center.
- An update is accepted only from this project's own releases, with the listed checksum and newer than the installed version.
  A package is checked again as the administrator before it is installed.
- When the package manager or Flatpak installed a new version while MyGS is open, or only in the tray, MyGS notices within a minute and
  shows one notice with "Restart to finish", again a day later while the restart waits, never during a game. With the window closed it
  is a notification of the desktop. Downloads and Settings › About offer the restart too.
- A restart finishes it. MyGS does not restart while a game or a download runs, and says so.

## Add-ons: emulators, launchers and recomps

- Emulators and launchers are add-ons with their own repositories and licences. They install from a signed list or from an address.
- Before an install you see what it is and where it comes from, and agree to exactly that version. A list or a file that changed asks again.
- Recompiled games described by a `recomplauncher.json` install from their releases. You supply your own game file.
- Add-ons can add settings, achievements, cheats and mods to a game's page. See the [add-on standard](extensions/STANDARD.md).

## Settings

- Defaults live in Settings, changes for one game in that game's panel, and each choice has one place.
- The host describes its settings pages and every app draws them, so all apps show the same.
- English and Arabic, with the whole layout mirrored.

## Privacy

- MyGS has no account and no server of its own. It contacts the stores you signed in to, the lists you added, the
  services for pictures and game facts, and the update file of this project.
- Logs hold no credentials. A device in your group can ask a host for the newest lines of its log, for finding a problem;
  paths are taken out of them. A diagnostic export contains only a fixed set of fields.

## Not there yet

- Guests and shared sessions with people outside the group.
- Hosts on Windows or macOS, and apps for iOS.
- More than one game at a time on one host.
