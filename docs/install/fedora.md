# Fedora

For Fedora 44 or newer. On an older one, use the [Flatpak](flatpak.md). On Silverblue, Kinoite and Bazzite, use the [tar](linux.md) or the [AppImage](appimage.md).

## The short way

```sh
curl -fsSL https://install.mygamestation.app | sh
```

It says what it will do, asks, and then does everything on this page. The same command updates MyGS later: it finds the version you
have, and does nothing when that is the newest.

## By hand

1. [Download the package](https://get.mygamestation.app/fedora).
2. In the folder it is in:

   ```sh
   sudo dnf install ./mygs-*.x86_64.rpm
   ```

## Firewall

Your other devices reach this one over UDP 48189 and 48190. The one-line installer opens them. By hand:

```sh
sudo firewall-cmd --permanent --add-service=mygs
sudo firewall-cmd --reload
```

## Then

Open MyGS from the menu. Sign in to your stores in Settings, and add your other devices under **Devices**.

## Update

New versions come with the updates of your system, once it knows the MyGS repository. The one-line installer adds that, also
where MyGS is installed already. MyGS itself also tells you about a new version, and installs it when you say so.

To add the repository by hand:

```sh
sudo curl -fsSLo /etc/yum.repos.d/mygs.repo https://repo.mygamestation.app/fedora/mygs.repo
sudo dnf install mygs
```

dnf shows the fingerprint of the key and asks once.

dnf looks for new versions at most every six hours. To look now: `sudo dnf upgrade --refresh mygs`.

The key that signs the packages is `2855 4F8C 21F1 A748 4904  658C B672 E5EC 14CD 890B`.

## Remove

```sh
mygs --tray --quit
sudo dnf remove mygs
```

Your games, saves and settings stay. To remove those too, delete `~/.config/mygs`, `~/.config/mygs-desktop`,
`~/.config/mygs-host`, `~/.local/share/mygs`, `~/.local/share/mygs-desktop` and `~/Games/MyGS`. **Saves that are not in a store's
cloud are gone then.**
