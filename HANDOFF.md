# Handoff: Hazama LiveMaker (`死月妖花 ～四月八日～`)

Краткая памятка для продолжения разработки (и для ИИ-агента, если будешь работать с ним).

## 1. О проекте

Это нативный рекомпайл / движок на **Rust (`edition = 2024`)** для визуальной новеллы **死月妖花 ～四月八日～ (Shigatsu Youka, Ver 2.0.0.4)** на движке **LiveMaker 3 (версия байткода 117, TpWord 105)**.

- Читает оригинальный VFF-архив прямо из `死月妖花～四月八日～.exe` без распаковки.
- Поддерживает HD-режим (до 1440p, переключение по `F8`) через внешний `hd.pak` (WebP) и `movies-hd` (MP4), при этом вся логика скриптов/координат остаётся в оригинальных 960×540.
- Основная платформа — Windows x64 (`windows-sys`), также поддерживается проверка библиотеки под Android (`aarch64-linux-android`).

## 2. Что уже лежит в этом репозитории

- `src/` — исходный код движка (VM, LiveParser, сцена, GAL-декодер, LiveCinema, эффекты/переходы, звук, HD-пак, Windows-окно).
- `tools/`, `tests/`, `examples/` — вспомогательные утилиты, тесты и диагностика.
- `notes/` — **весь контекст и история разработки**:
  - `notes/2026-12-15-audit/RESEARCH.md` — разбор внутреннего устройства LiveMaker 3, сверка с открытыми рекомпайлами и список расхождений.
  - `notes/2026-12-18-0.6.17.md` — последний зафиксированный билд `0.6.17`, метрики покадровой сверки с оригиналом и следующие шаги.
  - `notes/2026-11-28-hd-pak.md` — устройство `hd.pak`, 1440p-рендера и HD-видео.
  - `notes/2026-12-05-coverage.md` — аудит покрытия команд/функций/TpWord.
  - `notes/codex-tasks/` — подробные ТЗ и отчёты предыдущих сессий.
- `research-lm/` — 4 референсных open-source рекомпайла/исследования LiveMaker:
  - `livemaker_player` (C#, главный источник по IDA-картам, таймлайну LiveCinema, эффектам и сохранениям)
  - `Tyranor-Next-Livemaker3` (Rust + Android)
  - `lmport` (Rust + SDL2)
  - `livenyan` (Rust + SDL3)
- `assets/doc-text/` — текстовые слои/OCR для документов в игре.
- `assets/hazama-save-sample/` — копия рабочих сейвов (открытые главы/референс/слоты 2, 4, 150) для быстрой проверки без прохождения с нуля.

## 3. Где взять игру и тяжёлые ассеты (GitHub Releases)

Файлы больше 100 МБ не хранятся в Git — они приложены к релизу **`v0.6.17-assets`** прямо в этом приватном репозитории (вкладка **Releases**):

1. `game-4gatsu-8ka-2.0.0.4.zip` (~963 МБ) — оригинальная игра (`死月妖花～四月八日～.exe`, `live.dll`, `save.dat`, `Readme.txt`).
   Распаковать в `assets/game/`.
2. `hd-pack.zip` (~852 МБ, опционально) — `hd.pak` + `hd-index.tsv` (HD-текстуры WebP).
   Распаковать в `assets/hd-pack/`.
3. `movies-hd.zip` (~41 МБ, опционально) — апскейл видео титульного экрана (`MOVIE/タイトル1.mp4`, `タイトル2.mp4`).
   Распаковать в `assets/movies-hd/`.
4. `hazama-livemaker-0.6.17-win64.exe` (~3.6 МБ, опционально) — готовый релизный билд `0.6.17`.

## 4. Быстрый старт на Windows

### Требования
- **Rust** (`rustup`, свежий stable с поддержкой `edition = 2024`).
- **FFmpeg** в `PATH` (или указать путь в `ffmpeg-path.txt`) — нужен для декодирования видеофона и Ogg-аудио.

### Сборка и запуск
```powershell
# 1. Проверить сборку и тесты
cargo test
cargo build --release
```

Рядом с `target/release/hazama-livemaker.exe` (или в отдельной папке запуска) положи текстовые файлы-указатели:
- `game-path.txt` -> путь к папке `assets/game` (или к `死月妖花～四月八日～.exe`)
- `save-path.txt` -> путь к `assets/game/save.dat` (оригинальный сейв, только чтение)
- `doc-text-path.txt` -> путь к `assets/doc-text`
- `hd-pak-path.txt` -> путь к `assets/hd-pack/hd.pak` (опционально)
- `hd-movies-path.txt` -> путь к `assets/movies-hd` (опционально)
- `ffmpeg-path.txt` -> путь к `ffmpeg.exe` (если `ffmpeg` не в `PATH`)

Если хочешь сразу тестировать открытые главы и Референс — скопируй содержимое `assets/hazama-save-sample/` в папку `hazama-save/` рядом с `.exe`.

### Полезные консольные команды
См. также [README.md](README.md):
```powershell
cargo run --release -- inspect assets/game
cargo run --release -- trace assets/game
cargo run --release -- title assets/game title.png
cargo clippy -- -D warnings
```

## 5. Текущее состояние (версия `0.6.18` WIP поверх `0.6.17`)

- В `Cargo.toml` версия уже поднята до **`0.6.18`** (последние правки от 24.12.2026: добавлен `src/effects/wipes.rs`, дорабатывались `effects.rs`, `vm.rs`, `preview.rs`, `cinema.rs`, `gal.rs`, `scene.rs`).
- Стабильный зафиксированный срез описан в `notes/2026-12-18-0.6.17.md`:
  - Починены связи сегментов LiveCinema, приоритеты отрисовки, `WHITE` (12) / `FLASH` (14), `MakeNameAvailable` / `Cabinet` для коллизий имён на заднем экране, `TextIns` (`Hist`), `MovieStop` (`Wait`/`StopEvent`).
  - Все 221 ускоренных прогонов сценариев доходят до конца.
- **Куда смотреть дальше** (из `notes/2026-12-18-0.6.17.md` и `notes/2026-12-15-audit/RESEARCH.md`):
  1. Довести `BLURWHITE` (эффект 25) и остальные переходы (`src/effects/wipes.rs` / `effects.rs`) до совпадения с оригиналом.
  2. Проверить блокировку обновления в обработчиках (`NotUpdate`) и момент фиксации `GameSave`.
  3. Допроверить расхождения по кнопкам/меню/скипу/таймингам на живом прохождении в сравнении с оригиналом.
