# Flatpak

MyGS as one package for any distribution with Flatpak, for 64-bit Linux and a processor with AVX2. The runtime and the graphics parts come from Flathub.

**Not every Steam game starts in the Flatpak.** A Windows game starts when Steam Cloud keeps its saves and they are in its Proton prefix. A Linux game, a game that saves in its own folder, a game without Steam Cloud and play without a connection need another package. Signing in, the library and downloads work for all of them.

1. Download `MyGS-<version>-x86_64.flatpak` from the [releases](https://github.com/my-game-station/mygs/releases).
2. Install it:

   ```sh
   flatpak install --user ./MyGS-*-x86_64.flatpak
   ```

3. Open MyGS from the menu.

A game runs in a sandbox of its own inside the Flatpak. When it is streamed, it sees only the controllers of the players.

That sandbox keeps a game from picking up the wrong controller, keyboard or mouse. It does not protect you from a harmful game: such a
game can still change MyGS's own data, and through MyGS reach everything the Flatpak may use. Flatpak keeps it from the rest of your device.

## Controllers

A Flatpak cannot install the rule that lets MyGS create controllers for players on other devices, and use a DualSense or DualShock 4
fully. Copy it once:

```sh
sudo cp "$(flatpak info --show-location app.mygamestation.MyGS)/files/lib/mygs/share/70-mygs-controllers.rules" /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=misc
```

## Games on other drives

MyGS sees `/mnt`, `/media`, `/run/media` and Steam's folder. For another folder:

```sh
flatpak override --user --filesystem=/path/to/games app.mygamestation.MyGS
```

Then restart MyGS.

## Firewall

Your other devices reach this one over UDP 48189 and 48190.

With firewalld:

```sh
sudo firewall-cmd --permanent --add-port=48189-48190/udp
sudo firewall-cmd --reload
```

With ufw:

```sh
sudo ufw allow 48189:48190/udp
```

## Update

Install the newer file the same way. MyGS itself does not look for updates in the Flatpak.

## Remove

```sh
flatpak uninstall --user app.mygamestation.MyGS
```

Your games, saves and settings stay in `~/.var/app/app.mygamestation.MyGS`. Add `--delete-data` to remove them too. **Saves that are not in a store's
cloud are gone then.**
