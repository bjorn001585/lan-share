# LAN Share

Обмен файлами в локальной сети на Tauri 2 + Rust + Next.js (статический экспорт).

## 1. Что установить (один раз)

| Что | Как |
| --- | --- |
| Rust (stable) | https://rustup.rs |
| Node.js 20+ и pnpm | https://nodejs.org, затем `npm i -g pnpm` |

Системные зависимости:

- **Windows 10/11**: «Microsoft C++ Build Tools» (компонент «Разработка классических приложений на C++»). WebView2 в Windows 11 уже есть.
- **macOS**: `xcode-select --install`
- **Linux (Debian/Ubuntu)**:
  ```bash
  sudo apt update
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
    libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
  ```
  Fedora: `sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file libappindicator-gtk3-devel librsvg2-devel && sudo dnf group install "c-development"`
  Arch: `sudo pacman -S webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module libappindicator-gtk3 librsvg`

## 2. Запуск в режиме разработки

```bash
pnpm install
pnpm tauri:dev
```

## 3. Сборка установщика

```bash
pnpm install
pnpm tauri:build
```

Готовые файлы лежат в `src-tauri/target/release/bundle/`:

- Windows: `msi/*.msi` и `nsis/*-setup.exe`
- macOS: `macos/LAN Share.app` и `dmg/*.dmg`
- Linux: `deb/*.deb`, `rpm/*.rpm`, `appimage/*.AppImage`

Tauri собирает только под ту ОС, на которой запущен. Чтобы получить установщики для всех трёх систем,
собирайте на каждой ОС отдельно или через GitHub Actions (`tauri-apps/tauri-action`).

Иконки пересоздаются из `src-tauri/app-icon.png`: `pnpm tauri icon src-tauri/app-icon.png`.

## 4. Сеть и брандмауэр

- UDP **53317**: обнаружение устройств (broadcast)
- TCP **53318**: подключения и передача файлов

Порты можно поменять в настройках, но на всех устройствах они должны совпадать. При первом запуске
Windows спросит разрешение для брандмауэра. Разрешите доступ для **частных** сетей.
На Linux с ufw: `sudo ufw allow 53317/udp && sudo ufw allow 53318/tcp`.

## Где хранятся данные

SQLite (`lanshare.db`: профиль, настройки, история, доверенные устройства) лежит в папке данных приложения:

- Windows: `%APPDATA%\com.lanshare.desktop\`
- macOS: `~/Library/Application Support/com.lanshare.desktop/`
- Linux: `~/.local/share/com.lanshare.desktop/`
