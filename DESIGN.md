# コーディング設計書: uro2

## 概要

Raspberry Pi Pico (RP2040) を USB HID マウスデバイスとして動作させ、数秒ごとに 1 ピクセルずつランダムにうろうろ移動し続けるファームウェア。

---

## 環境

| 項目 | 内容 |
|------|------|
| 言語 | Rust (edition 2024) |
| ターゲット | `thumbv6m-none-eabi` (Raspberry Pi Pico / RP2040) |
| ビルドシステム | Cargo |
| デバッグ/書き込み | `elf2uf2-rs` または `probe-rs` (picoprobe) |

---

## 主要クレート

| クレート | バージョン (目安) | 用途 |
|---------|-----------------|------|
| `rp2040-hal` | 0.12 | RP2040 ペリフェラル HAL |
| `rp2040-boot2` | 0.3 | 2 段目ブートローダ |
| `usb-device` | 0.3 | USB デバイスフレームワーク |
| `usbd-hid` | 0.10 | HID クラス実装 |
| `embedded-hal` | 1.0 | 抽象トレイト |
| `cortex-m` | 0.7 | Cortex-M ランタイム |
| `cortex-m-rt` | 0.7 | 割り込みベクタ・スタートアップ |
| `panic-halt` | 1.0 | パニックハンドラ |

---

## ディレクトリ構成

```
uro2/
├── Cargo.toml
├── Cargo.lock
├── .cargo/
│   └── config.toml          # ターゲット・リンカ設定
├── memory.x                 # RP2040 メモリレイアウト + .boot2 セクション配置
├── build.rs                 # memory.x をリンカに渡す
├── src/
│   └── main.rs              # エントリーポイント
└── DESIGN.md                # 本設計書
```

---

## 設定パラメータ（`main.rs` 先頭に定数として定義）

簡単に変更できるよう、定数としてまとめる。

```rust
/// マウスを動かす間隔（ミリ秒）
const MOVE_INTERVAL_MS: u64 = 5_000;

/// 1 回の移動量（HID delta 値, -127〜127）
const MOVE_STEP: i8 = 1;

/// 水晶発振器周波数（Hz）: Raspberry Pi Pico および多くの RP2040 ボードは 12 MHz
const XTAL_FREQ_HZ: u32 = 12_000_000;

/// デバッグ LED: true にするとマウス動作のたびにオンボード LED が一瞬点灯する
/// オンボード LED のないボードを使う場合は false に設定する
const DEBUG_LED: bool = true;

/// LED 点灯時間（ミリ秒）
const DEBUG_LED_ON_MS: u64 = 50;

/// 移動パターン: (dx, dy) を順に繰り返す
const MOVE_PATTERN: &[(i8, i8)] = &[
    ( MOVE_STEP,  0),   // 右
    ( 0,  MOVE_STEP),   // 下
    (-MOVE_STEP,  0),   // 左
    ( 0, -MOVE_STEP),   // 上
];
```

> **変更方法**
> - 間隔を変えたい → `MOVE_INTERVAL_MS` を変更
> - 移動量を変えたい → `MOVE_STEP` を変更
> - 動きのパターンを変えたい → `MOVE_PATTERN` を編集
> - デバッグ LED を無効化 → `DEBUG_LED = false` に変更（コードサイズへの影響なし）
> - LED 点灯時間を変えたい → `DEBUG_LED_ON_MS` を変更
> - 水晶周波数が異なるボードを使う場合 → `XTAL_FREQ_HZ` を変更

---

## USB HID 設定

- **デバイスクラス**: HID（デバイス記述子レベルは 0、HID クラスはインターフェース記述子で定義）
- **サブクラス**: 0 (None)
- **プロトコル**: 0 (None) ※ Boot Protocol は使用しない
- **エンドポイント**: IN のみ（`HIDClass::new_ep_in`）
- **HID デスクリプタ**: マウス用（ボタン 3 個、X/Y 相対移動、ホイール）
- **レポート形式**: `usbd-hid` の `MouseReport` 構造体を使用
- **VID/PID**: `0x1209` / `0x0001` (pid.codes テスト用 VID を使用)

```rust
// usbd-hid が提供する MouseReport
pub struct MouseReport {
    pub buttons: u8,  // ビットフラグ (bit0=左, bit1=右, bit2=中)
    pub x: i8,        // 相対移動 X
    pub y: i8,        // 相対移動 Y
    pub wheel: i8,    // ホイール
    pub pan: i8,      // 横スクロール
}
```

---

## 処理フロー

メインループはステートマシンとして実装されており、`match state { ... }` で各状態を遷移する。

### 状態一覧

| 状態 | 説明 |
|------|------|
| `WaitingForUsb` | USB enumeration 待ち。`Configured` になったら即 `SendReport` へ |
| `SendReport` | レポートを送信。`DEBUG_LED == true` なら `LedOn` へ、そうでなければ `Idle` へ |
| `Idle { last_move_us }` | インターバル待機。`MOVE_INTERVAL_MS` 経過で `SendReport` へ |
| `LedOn { led_start_us, next_last_move_us }` | LED 点灯中。`DEBUG_LED_ON_MS` 経過後に消灯して `Idle` へ |

いずれの状態でも USB 接続が切れた場合は `WaitingForUsb` へ戻る。

### 状態遷移図

```
起動
 │
 ▼
クロック初期化 (125 MHz)
 │
 ▼
GPIO 初期化（ボード固有の LED ピン = push-pull 出力、下記「ボード移植」参照）
 │
 ▼
USB バス / HID デバイス初期化
 │
 ▼
タイマー初期化 (RP2040 Timer)
 │
 ▼
state = WaitingForUsb
 │
 ▼
ループ開始
 │
 ├─[毎ループ]─→ usb_dev.poll()  ← USB ハンドシェイク処理
 │
 └─ match state
        │
        ├─ WaitingForUsb
        │      │ Configured になった?
        │      │ Yes ──→ SendReport
        │      │ No  ──→ WaitingForUsb (継続)
        │
        ├─ SendReport
        │      │ MOVE_PATTERN から (dx, dy) 取得して push_input()
        │      │ DEBUG_LED == true? ──Yes──→ LED 点灯 → LedOn
        │      │                    ──No───→ Idle { last_move_us = now }
        │
        ├─ Idle { last_move_us }
        │      │ MOVE_INTERVAL_MS 経過?
        │      │ Yes ──→ SendReport
        │      │ No  ──→ Idle (継続)
        │
        └─ LedOn { led_start_us, next_last_move_us }
               │ DEBUG_LED_ON_MS 経過?
               │ Yes ──→ LED 消灯 → Idle { last_move_us = next_last_move_us }
               │ No  ──→ LedOn (継続)
```

> **接続直後の挙動**: `WaitingForUsb` から `SendReport` に直接遷移するため、USB 接続が完了した瞬間にレポートを送信し、その後 `MOVE_INTERVAL_MS` 毎に繰り返す。

---

## メモリマップ (`memory.x`)

```
MEMORY {
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
    FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100
    RAM   : ORIGIN = 0x20000000, LENGTH = 256K
}

/* .boot2 セクションを 0x10000000 に明示配置（ブートROM の CRC 検証に必須） */
SECTIONS {
    .boot2 ORIGIN(BOOT2) : {
        KEEP(*(.boot2));
    } > BOOT2
} INSERT BEFORE .vector_table;
```

---

## ビルド手順

```bash
# ターゲット追加（初回のみ）
rustup target add thumbv6m-none-eabi

# ビルド
cargo build --release
```

### 書き込み方法 A: elf2uf2-rs（BOOTSEL ボタン方式）

```bash
# elf2uf2-rs インストール（初回のみ）
cargo install elf2uf2-rs

# Pico を BOOTSEL ボタンを押しながら USB 接続 → RPI-RP2 ドライブとしてマウントされる
# .cargo/config.toml の runner が "elf2uf2-rs -d" の場合
cargo run --release
```

### 書き込み方法 B: probe-rs（デバッガ経由、picoprobe 等）

```bash
# probe-rs インストール（初回のみ）
cargo install probe-rs-tools

# .cargo/config.toml の runner コメントを切り替える:
#   runner = "probe-rs run --chip RP2040"
cargo run --release
```

---

## ボード移植ガイド

### 他社製 RP2040 互換ボード

変更が必要な箇所は最小限で、コードのほぼ全体をそのまま再利用できる。

| 変更箇所 | 内容 |
|---------|------|
| `XTAL_FREQ_HZ` | 水晶周波数が異なる場合に変更（多くのボードは 12 MHz） |
| `pins.gpio25` (`main.rs`) | ボードのオンボード LED ピンに合わせて変更（例: Adafruit Feather RP2040 は `gpio13`）|
| `DEBUG_LED` | オンボード LED がないボードでは `false` に設定 |

### RP2350 への移行

HID ロジック（ステートマシン・レポート送信部分）はそのまま流用できる。
HAL/PAC 差し替えとリンカ設定の変更が必要になる。

| 変更箇所 | 内容 |
|---------|------|
| `Cargo.toml` | `rp2040-hal` → `rp235x-hal`、`rp2040-boot2` を削除 |
| `main.rs` | BOOT2 セクション（`static BOOT2`）を削除 |
| `.cargo/config.toml` | `target = "thumbv8m.main-none-eabihf"` に変更 |
| `memory.x` | RP2350 のフラッシュ/RAM マップに合わせて変更 |

---

## 今後の拡張候補（現時点では実装しない）

- ランダムウォーク（疑似乱数を使ったランダム方向）
- 設定を Flash に保存して再起動後も保持
