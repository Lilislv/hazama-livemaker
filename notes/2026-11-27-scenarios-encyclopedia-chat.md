# 2026-11-27: прогон и доводка сценариев, «事典» и «雑談»

## Цель этапа
Проверить и довести до чистого прохождения (без падений VM/сцены, с корректной вёрсткой и возвратом на предыдущие экраны и титульник):
1. **«事典»** (Энциклопедия, `タイトル事典`, `00001878.lsb`) — все категории (`人物`, `場所` с вложенной картой `元木町全景` и карточками мест, `事件`, `物` включая записи с аудиоплеером/слайдером, `ヘルプ` с текстовым меню), тексты описаний и возврат на титульник.
2. **«雑談»** (Беседы, `タイトル雑談`, `0000189A.lsb` + `000018BF.lsb`) — вступительный диалог, пагинация тем (`新しい話題`/`古い話題`), чтение тем и выборы внутри бесед (`選択肢0`/`選択肢1`), подэкраны `情報ボタン` («これまでの雑談») и `ヘルプボタン` («アイコン説明»), прощальный диалог и возврат на титульник.
3. **Чтение сценариев**:
   - все 7 сценарных материалов из «Референса» (`#4`, `#9`, `#10`, `#12`, `#13`, `#14`, `#18`);
   - все доступные главы основного сюжета с титульного экрана (`タイトル開始` → `ロードシールド` → навигатор → чтение, выборы/разблокировки, возврат).
4. **Регрессии и бонус-проверка**: все 5 пунктов меню титульника (включая `タイトル中断` / `0000227A.lsb`) и регрессия «Референса» (`REF_CHOICE=1` и `REF_CHOICE=0`, 20/20 материалов).

---

## Найденные проблемы и исправления

### 1. База данных (динамические таблицы для «雑談» и «事典»)
- **Проблема (`0000189A.lsb:740`, `0000189A.lsb:667`)**: при открытии «雑談» и переходах по страницам вызывались нереализованные функции LiveParser `0x59` (`DBAddField`), `0x5b` (`DBAddRecord`) и `0x5c` (`DBDeleteRecord`).
- **Исправление** ([src/database.rs](file:///d:/ns2/livemaker/src/database.rs), [src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)):
  - В `Table` добавлено хранение значений по умолчанию `defaults: Vec<String>` (синхронизируется при `load()`).
  - Реализованы `Database::add_field` (`0x59`), `Database::add_record` (`0x5b`, инициализация новой строки значениями по умолчанию) и `Database::delete_record` (`0x5c`, удаление текущей строки с ограничением курсора `cursor = cursor.min(rows.len().saturating_sub(1))`, чтобы циклы вида `While DBPosition() < DBCount() - 1` гарантированно завершались).

### 2. Функции LiveParser (`Replace`, `DBDirect*`, строки, массивы)
- **Проблема**:
  - `0000189A.lsb:779` и `0000227A.lsb:281` («中断»): `0x53` (`Replace`) вызывалась с 3–5 аргументами (`all`, `ignore_case`).
  - `00001878.lsb:1481`, `1775` («事件»/«物»): `0x72` (`DBDirectStr`) вызывала `fallback.as_text()?` заранее и падала с `expected a string value`, когда в качестве значения по умолчанию передавалось число `1000` (громкость/длительность звука).
  - `00001878.lsb:1758` («物»): отсутствовала `0x6c` (`DBDirectInt`, а рядом `0x6e` — `DBDirectReal`).
  - В вспомогательных скриптах и меню встречались `0x07` (`Copy`), `0x09` (`Delete`), `0x0a` (`JDelete`), `0x7e` (`Min`), `0x85` (`AddDelimiter`), `0xa5` (`DelEmpty`).
- **Исправление** ([src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)):
  - Реализованы `0x07`, `0x09`, `0x0a`, `0x53` (3..=5 аргументов с поддержкой `all` и `ignore_case`), `0x6c`, `0x6e`, `0x7e`, `0x85`, `0xa5`.
  - В `0x72` (`DBDirectStr`) fallback вычисляется лениво через `format_value(&fallback)?`.

### 3. Текстовое меню (`Menu` / `MenuClose`), `Call` `@Result` и обработчики скриптов
- **Проблема (`00001878.lsb` → `ヘルプ` → `ノベルシステム/選択メニュー/■選択実行.lsb`)**:
  - Команда `Menu` (opcode 25) и `MenuClose` (opcode 26) не были реализованы, а текстовые пункты меню (без `.gal`-битмапов) не строились в `Scene::collect_layers` и не рендерились в `preview.rs`.
  - `■選択実行.lsb:9` проверяла `GetArraySize($@ParamStr)` — голое `$@ParamStr` не возвращало `Value::Array`.
  - `Call` не записывал возвращаемое значение `@Result` в целевую переменную вызывающего кадра.
  - Обработчики вроде `ON_BEFORE_OPEN` и `ON_SELECT` могут ссылаться на голый файл скрипта без `:label` (вход с индекса 0).
  - `AUTO_CLOSE`-меню должны удаляться при возврате из `ON_SELECT` до возобновления приостановленного вызывающего скрипта.
- **Исправление** ([src/menu.rs](file:///d:/ns2/livemaker/src/menu.rs), [src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs), [src/preview.rs](file:///d:/ns2/livemaker/src/preview.rs), [src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs), [src/main.rs](file:///d:/ns2/livemaker/src/main.rs)):
  - В `MenuItem` добавлены `width`/`height`, в `Menu` — `auto_close`.
  - Реализованы команды `Menu` (замер строк через `Scene::text_extent`, расчёт `WIDTH`/`HEIGHT`, запуск `ON_BEFORE_OPEN`), `MenuClose`, свойства `MENU_WIDTH (0x5b)`, `MENU_HEIGHT (0x5c)`, `HOVER_FONT_COLOR (0x17)`.
  - В `Scene::collect_layers` добавлен выпуск кликабельных слоёв `Kind::Caption` с `menu_item: Some(index)` для текстовых пунктов меню; в `preview.rs` добавлена подложка с рамкой для текстового `Kind::Menu`.
  - Реализованы `Call` `@Result`, возврат `Value::Array` для голых `$@ParamStr`/`$@ParamInt`, `resolve_handler` с поддержкой голых имён скриптов, `dispatch_menu_select` и закрытие `auto_close`-меню в `return_from()`.
  - `Title::run_click` / `wait_for_reader` в [src/main.rs](file:///d:/ns2/livemaker/src/main.rs) обновлены для работы с `dispatch_menu_select` и распознавания текстовых пунктов меню (`menu_item.is_some()`).

### 4. Системные переменные, пути в архиве, TpWord, `SliderNew`, `Cinema` и свойства сцены
- **Проблема (`00001878.lsb:580`)**: регистрозависимое сравнение `$@sender` (в скрипте в нижнем регистре) падало с `variable "@sender" has no value`.
  - **Исправление** ([src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)): все встроенные `@`-переменные (`@sender`, `@scrwidth`, `@scrheight`, `@tickcount`, `@paramcount`, `@paramstr`, `@paramint`, `@temp`, `@result` и др.) сопоставляются регистронезависимо.
- **Проблема (`00001878.lsb:758`, «場所» → `元木町全景`)**: одноразовая `AUTO_CLOSE`-анимация `Cinema` не завершалась и не удалялась, из-за чего подкарта города зависала с 0 кнопок.
  - **Исправление** ([src/cinema.rs](file:///d:/ns2/livemaker/src/cinema.rs), [src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs), [src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)): добавлены `Cinema::{set_frame, duration, frame, finished, finish}`, сохранение `AUTO_CLOSE` и событий в `cinema_layout_field`, чтение/запись `INDEX`/`COUNT` у `Cinema`, автоудаление завершённых `AUTO_CLOSE`-анимаций в `Scene::tick` и `finish_one_shot_cinemas()` при `Wait(..., 0, _)` в headless-режиме.
- **Проблема (`00001878.lsb:906`, «場所» → `中央公園`)**: путь `グラフィック\\\\背景\\\\中央公園素材\\中央公園前ワード用.gal` с двойными слэшами не находился в VFF-архиве.
  - **Исправление** ([src/archive.rs](file:///d:/ns2/livemaker/src/archive.rs)): `archive::normalize` схлопывает повторяющиеся `/` и `\`.
- **Проблема (`00001878.lsb:1257`)**: неподдерживаемое TpWord-событие `NOREPAGE` (и `REPAGE`).
  - **Исправление** ([src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)): обрабатываются как `TextFlow::Continue`.
- **Проблема (`00001878.lsb:1439`)**: `SetProp` писал `IGNORE_MOUSE` (81) на корневой экран `""` / `"\u{1}"`.
  - **Исправление** ([src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs)): `IGNORE_MOUSE` и `VISIBLE` на корневых слоях экрана принимаются без ошибки (no-op).
- **Проблема («物» → `Fascination`)**: запись со встроенным аудиоплеером создавала `SliderNew` (opcode 51).
  - **Исправление** ([src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs), [src/preview.rs](file:///d:/ns2/livemaker/src/preview.rs), [src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)): добавлен `Kind::Slider` и команда `SliderNew` (с опциональной загрузкой `.gal`-битмапа полосы).
- **Проблема (усечённые описания в «事典» до 22 px)**: скрипты энциклопедии вычисляли высоту прокручиваемого блока через `GetProp(msg, 79)` (`TEXT_HEIGHT = 0x50`), который возвращал 0.
  - **Исправление** ([src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs)): реализован `Scene::message_text_height` и обработка `TEXT_HEIGHT (0x50)` в `component_property` — высоты описаний стали корректными (94–669 px в зависимости от объёма текста).
- **Проблема (`00001878.lsb:272` при закрытии карточки места в «場所», а также `00001923.lsb:318`)**: `TextClr ()` с пустым выражением цели падал с `expected a value`, из-за чего кнопка `戻る` оставалась скрытой после закрытия `中央公園`.
  - **Исправление** ([src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs), [src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs)): добавлен `Scene::clear_messages()`; `TextClr ()` (или с пустой строкой) очищает текст всех компонентов `Kind::Message`.
- **Проблема (флаг `reading` после возврата на титульник)**: при выходе из «事典»/«雑談» на титульный экран `Title::wait_for_reader` оставлял `reading = true`.
  - **Исправление** ([src/main.rs](file:///d:/ns2/livemaker/src/main.rs)): `タイトル開始` учитывается как не-читающее состояние.

---

## Результаты прогонов и проверок

### 1. Глубокий аудит реальной игры (`4gatsu_8ka_Ver2.0.0.4`, snapshot-копия сохранения)

| Набор / Экран | Покрытие | Результат | Детали |
|---|---|---|---|
| **«事典» (`core_deep_audit::encyclopedia`)** | 5/5 разделов | **PASS** | `人物` (4/6 записей, 399–669 px), `場所` (`元木町全景` → 6 мест → `中央公園` 164 px → `戻る` → подкарта → `場所` → титульник), `事件` (4/4 записей, 94–194 px), `物` (4/9 записей включая `Fascination` 419 px со слайдером, `再生`, `リピート`), `ヘルプ` (меню из 8 пунктов, чтение 3 стр., `ヘルプ終了`). Во всех 5 случаях чистый возврат на титульник (`reading=false`, `title=true`). |
| **«雑談» (`core_deep_audit::chat`)** | Полный цикл | **PASS** | Вступление («さて、何のお話をしましょうか。», `残ポイント 52`, 2 стр.) → 19 кнопок; пагинация `新しい話題` → `古い話題` + 4 темы; чтение `選択肢0` (4 стр. → выбор `選択肢0` → 4 стр.), `選択肢1` (7 стр.), `選択肢2` (3 стр. → выбор `選択肢0` → 4 стр.), `選択肢3` (8 стр.); `情報ボタン` (`情報0`..`情報4`) и `ヘルプボタン` (`ヘルプ本文` 667 симв.) с проверкой закрытия через `戻る`; выход через `戻る` с прощальным диалогом на титульник (`reading=false`, `title=true`). |
| **Референс: сценарные материалы (`core_deep_audit::scenarios`)** | 7/7 сценариев | **PASS** | `#4` (ID 1, 34 стр.), `#9` (ID 5, 31 стр.), `#10` (ID 73, 30 стр.), `#12` (ID 6, 28 стр.), `#13` (ID 8, 48 стр.), `#14` (ID 301, 58 стр.), `#18` (ID 9, 49 стр.) — итого **278 стр.**, все возвращаются в обзор Референса. |
| **Основной сюжет (`core_deep_audit::scenarios`)** | 13/13 открытых глав (из 14 в навигаторе; `決意` заблокирована без `開始`) | **PASS** | `四月病` (200), `四月八日の朝` (159), `前兆` (210), `始動` (58), `野次馬` (79), `好奇心` (172), `小さな探偵` (298), `警告` (152), `小さくも大きな鼓動` (104), `監視` (124), `自責` (109), `新村さん` (129 + выбор `リファレンス解禁土台0`), `過去へ馳せる夢` (73) — итого **1 867 стр.**, 0 ошибок. |
| **Титульные меню (`core_audit::menus`)** | 5/5 пунктов | **PASS** | `タイトルリファレンス`, `タイトル事典`, `タイトルドキュメント`, `タイトル雑談`, `タイトル中断` (`セーブ1`..`セーブ4` + `完了`). |
| **Панели (`core_actions::panels`)** | Референс + Документ + «事典» + «雑談» | **PASS** | Все переходы, наведения и возвраты без ошибок. |
| **Все материалы Референса (`core_reference_all::materials`)** | 20/20 (`REF_CHOICE=1` и `REF_CHOICE=0`) | **PASS** | 20/20 материалов без ошибок в обоих режимах выбора (сценарии на `menu:0` уходят в `READING`, остальные возвращаются в список). |

> **Примечание (некритичные предупреждения в stderr)**: в нескольких декоративных `.lcm` (`新.lcm`, `全体用ESC.lcm`, `中New.lcm`, `NEW.lcm`, `ルートエンド.lcm`, `概要用New.lcm`, `全体用New.lcm`) встречается неподдерживаемый тип записи `LiveCinema record 1`; движок штатно пропускает его без влияния на прохождение и интерфейс.

### 2. Автотесты, статический анализ и сборка
- Новые unit- и интеграционные тесты:
  - [src/archive.rs](file:///d:/ns2/livemaker/src/archive.rs): `normalize_collapses_repeated_slashes_and_backslashes`
  - [src/database.rs](file:///d:/ns2/livemaker/src/database.rs): `add_field_add_record_and_delete_record_clamp_cursor`
  - [src/cinema.rs](file:///d:/ns2/livemaker/src/cinema.rs): `one_shot_cinema_tracks_frame_duration_and_finish`
  - [src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs): `message_text_height_wraps_and_clear_messages_preserves_captions`, `auto_close_cinema_finishes_and_screen_ignore_mouse_is_noop`
  - [tests/probe.rs](file:///d:/ns2/livemaker/tests/probe.rs): `menu_lifecycle_bare_handlers_call_result_and_slider`, `text_clr_empty_and_extended_liveparser_functions`
- `cargo test`: **27/27 passed** (14 lib + 1 bin + 12 integration `probe`).
- `cargo clippy --all-targets -- -D warnings`: **0 предупреждений**.
- `cargo check --lib --target aarch64-linux-android`: **успешно** (`#![forbid(unsafe_code)]` сохранён).
- `cargo build --release`: бинарник обновлён в [dist/0.5.7/windows-x64/hazama-livemaker.exe](file:///d:/ns2/livemaker/dist/0.5.7/windows-x64/hazama-livemaker.exe) (2 089 984 байт).
- CLI smoke-проверки release-бинарника на `E:/Games/vns/jp/4gatsu_8ka_Ver2.0.0.4`:
  - `title-start`: 32 слоя, 3 видимых текстовых блока;
  - `title-navigator`: 27 слоёв, 2 видимых текстовых блока;
  - `title-play`: 3 слоя, 1 видимый текстовый блок.
