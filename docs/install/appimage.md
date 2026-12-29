# AppImage, for any Linux

One file that runs without being installed, with the parts for Steam, Epic, GOG and Amazon in it. It is therefore larger than the other downloads,
which fetch those parts when you sign in. It needs 64-bit Linux with glibc 2.43 or newer, and a processor with AVX2.
On an older system, use the [Flatpak](flatpak.md).

1. [Download the AppImage](https://get.mygamestation.app/appimage).
2. Make it executable: in the file's properties, or with

   ```sh
   chmod +x MyGS-*-x86_64.AppImage
   ```

3. Open it. If a system package is missing, MyGS says which and how to install it.

The first time, MyGS offers to install itself. It then moves the file to `~/Applications/MyGS.AppImage`, adds MyGS to the app menu, and
sets up controllers and the firewall with your password. Later you find this in Settings › About › Set up MyGS.

If you choose Not now, keep the file in a folder where it can stay: starting MyGS at login and the shortcuts of games use it.

## Update

MyGS tells you about a new version, and replaces the file when you say so.

## Controllers

MyGS sets this up when it installs itself. By hand: open MyGS once, then run this and restart the computer:

```sh
sudo install -m644 "$(command ls -t ~/.local/opt/mygs-appimage/*/share/70-mygs-controllers.rules | head -n1)" /etc/udev/rules.d/
```

Without it a DualSense may play as a plain controller, and players on your other devices may not be able to use theirs in games that
run here. To undo it, delete `/etc/udev/rules.d/70-mygs-controllers.rules`.

## Firewall

Your other devices reach this one over UDP 48189 and 48190. MyGS opens them when it installs itself. By hand:

With firewalld:

```sh
sudo firewall-cmd --permanent --add-port=48189-48190/udp
sudo firewall-cmd --reload
```

With ufw:

```sh
sudo ufw allow 48189:48190/udp
```

## Remove

Quit MyGS from its tray icon and delete the file and `~/.local/opt/mygs-appimage`. If MyGS installed itself, the file is
`~/Applications/MyGS.AppImage`; also delete `app.mygs.desktop.desktop` and `streamscope.desktop` in `~/.local/share/applications`, and
`~/.local/share/icons/hicolor/256x256/apps/app.mygs.desktop.png`. Your games, saves and settings stay. To remove those too, delete `~/.config/mygs`, `~/.config/mygs-desktop`,
`~/.config/mygs-host`, `~/.local/share/mygs`, `~/.local/share/mygs-desktop` and `~/Games/MyGS`. **Saves that are not in a store's
cloud are gone then.**
