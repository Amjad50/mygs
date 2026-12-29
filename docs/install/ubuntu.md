# Ubuntu

For Ubuntu 26.04 or newer. Older versions, and Debian 13, have an older glibc than this package needs: use the [Flatpak](flatpak.md) there.

## The short way

```sh
curl -fsSL https://install.mygamestation.app | sh
```

It says what it will do, asks, and then does everything on this page. The same command updates MyGS later: it finds the version you
have, and does nothing when that is the newest.

## By hand

1. Turn on 32-bit packages, which games need:

   ```sh
   sudo dpkg --add-architecture i386
   sudo apt update
   ```

2. [Download the package](https://get.mygamestation.app/ubuntu), and in the folder it is in:

   ```sh
   sudo apt install ./mygs_*_amd64.deb
   ```

## Firewall

Your other devices reach this one over UDP 48189 and 48190. The one-line installer opens them. By hand:

```sh
sudo ufw allow 48189:48190/udp
```

## Then

Open MyGS from the menu. Sign in to your stores in Settings, and add your other devices under **Devices**.

## Update

New versions come with the updates of your system, once it knows the MyGS repository. The one-line installer adds that, also
where MyGS is installed already. MyGS itself also tells you about a new version, and installs it when you say so.

To add the repository by hand:

```sh
sudo curl -fsSLo /etc/apt/keyrings/mygs.asc --create-dirs https://repo.mygamestation.app/mygs.asc
sudo curl -fsSLo /etc/apt/sources.list.d/mygs.sources https://repo.mygamestation.app/ubuntu/mygs.sources
sudo apt update && sudo apt install mygs
```

The key that signs the packages is `2855 4F8C 21F1 A748 4904  658C B672 E5EC 14CD 890B`.

## Remove

```sh
mygs --tray --quit
sudo apt remove mygs
```

Your games, saves and settings stay. To remove those too, delete `~/.config/mygs`, `~/.config/mygs-desktop`,
`~/.config/mygs-host`, `~/.local/share/mygs`, `~/.local/share/mygs-desktop` and `~/Games/MyGS`. **Saves that are not in a store's
cloud are gone then.**
