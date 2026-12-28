# Flatpak

MyGS as one package for any distribution with Flatpak, for 64-bit Linux and a processor with AVX2. The runtime and the graphics parts come from Flathub.

**Steam games do not start in the Flatpak yet.** Signing in, the library and downloads are there. To play Steam games on this device, use another package.

MyGS comes from our own signed repository, not from Flathub. One command adds the repository and installs MyGS:

```sh
flatpak install --user https://repo.mygamestation.app/flatpak/MyGS.flatpakref
```

Or open [MyGS.flatpakref](https://repo.mygamestation.app/flatpak/MyGS.flatpakref) with your software center.

Then open MyGS from the menu. If it is not there yet, sign out and in once.

Without the repository, download `MyGS-<version>-x86_64.flatpak` from the [releases](https://github.com/my-game-station/mygs/releases)
and install that file: `flatpak install --user ./MyGS-*-x86_64.flatpak`. It does not get new versions by itself.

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
sudo modprobe -a uhid uinput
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

Your software center updates MyGS with your other Flatpaks, or:

```sh
flatpak update app.mygamestation.MyGS
```

While MyGS is open it also tells you of a new version that Flatpak found, and "Update now" has Flatpak install it. A MyGS that was installed from
a downloaded file has nowhere to look: install the newer file the same way.

## Remove

```sh
flatpak uninstall --user app.mygamestation.MyGS
```

Your games, saves and settings stay in `~/.var/app/app.mygamestation.MyGS`. Add `--delete-data` to remove them too. **Saves that are not in a store's
cloud are gone then.**
