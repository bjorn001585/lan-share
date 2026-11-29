# LAN Share

Приложение для обмена файлами и сообщениями в локальной сети. Создано на Tauri 2, Rust и Next.js (статический экспорт).

## 1. Что установить (один раз)

| Что | Как |
| --- | --- |
| Rust (stable) | https://rustup.rs |
| Node.js 20+ и pnpm | https://nodejs.org, затем `npm i -g pnpm` |

Системные зависимости:

- **Windows 10/11**: Microsoft C++ Build Tools с компонентом «Разработка классических приложений на C++». WebView2 обычно уже установлен в Windows 11.
- **macOS**: инструменты командной строки Xcode:
  ```bash
  xcode-select --install
  ```
- **Linux (Debian/Ubuntu)**:
  ```bash
  sudo apt update
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
    libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
  ```
- **Linux (Fedora)**:
  ```bash
  sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file \
    libappindicator-gtk3-devel librsvg2-devel
  sudo dnf group install "c-development"
  ```
- **Linux (Arch)**:
  ```bash
  sudo pacman -S webkit2gtk-4.1 base-devel curl wget file openssl \
    appmenu-gtk-module libappindicator-gtk3 librsvg
  ```

## 2. Запуск в режиме разработки

Из корневой папки проекта выполните:

```bash
pnpm install
pnpm tauri:dev
```

## 3. Сборка установщика

Из корневой папки проекта выполните:

```bash
pnpm install
pnpm tauri:build
```

Готовые файлы находятся в `src-tauri/target/release/bundle/`:

- **Windows**: `msi/*.msi` и `nsis/*-setup.exe`
- **macOS**: `macos/LAN Share.app` и `dmg/*.dmg`
- **Linux**: `deb/*.deb`, `rpm/*.rpm`, `appimage/*.AppImage`

Tauri собирает приложение для той ОС, на которой запущена сборка. Чтобы подготовить установщики для Windows, macOS и Linux, собирайте приложение на каждой ОС отдельно или настройте сборку через GitHub Actions с помощью `tauri-apps/tauri-action`.

Иконки приложения пересоздаются из `src-tauri/app-icon.png` командой:

```bash
pnpm tauri icon src-tauri/app-icon.png
```

### macOS: если система сообщает, что приложение повреждено

Если macOS показывает предупреждение, что **LAN Share повреждено** и его нельзя открыть, сначала убедитесь, что вы скачали приложение из доверенного источника — например, из официального GitHub Release проекта.

Если приложение находится в папке «Программы», откройте Терминал и выполните:

```bash
xattr -cr "/Applications/LAN Share.app"
```

Если приложение находится в другом месте, замените путь в команде на фактический путь к `LAN Share.app`. После этого попробуйте открыть приложение снова через Finder.

> Эта команда удаляет расширенные атрибуты приложения, включая карантинный атрибут macOS. Используйте её только для приложения из источника, которому доверяете.

## 4. Сеть и брандмауэр

LAN Share использует следующие порты:

- **UDP 53317** — обнаружение устройств через broadcast.
- **TCP 53318** — подключения и передача файлов.

Порты можно изменить в настройках приложения. Для связи между устройствами значения портов должны совпадать.

При первом запуске Windows может запросить разрешение для брандмауэра. Разрешите доступ в **частных сетях**.

На Linux с `ufw` откройте порты командами:

```bash
sudo ufw allow 53317/udp
sudo ufw allow 53318/tcp
```

## Где хранятся данные

База SQLite `lanshare.db` содержит профиль, настройки, историю и список доверенных устройств. Она находится в папке данных приложения:

- **Windows**: `%APPDATA%\\com.lanshare.desktop\\`
- **macOS**: `~/Library/Application Support/com.lanshare.desktop/`
- **Linux**: `~/.local/share/com.lanshare.desktop/`
