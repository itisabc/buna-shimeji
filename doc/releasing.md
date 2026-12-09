# 配布とリリース（Releasing）

リリース用 zip の作成と GitHub Release の手順をまとめたドキュメントです（メンテナ向け）。

## 1. 配布物（zip）の構成

```
buna-shimeji-v0.1.4-win64/
├─ shimeji.exe
├─ conf/
│   ├─ actions.xml
│   ├─ behaviors.xml
│   ├─ Mascot.xsd
│   ├─ TintPalette.xsd
│   ├─ lang/            (en.toml, ja.toml)
│   └─ settings.toml    ← conf/settings.default.toml をリネームして同封
├─ img/
│   ├─ GamingShimeji/   (色づけの見本・conf/tint.xml 付き)
│   ├─ KuroShimeji/
│   ├─ PastelShimeji/   (色づけの見本・conf/tint.xml 付き)
│   └─ Shimeji/
├─ README.md
└─ LICENSE
```

ポイント:

- `shimeji.exe` と **同じフォルダ**に `conf/` と `img/` が必要です（欠けると起動時エラーになります）。
- Arm64 版のフォルダ名は `buna-shimeji-v0.1.4-win-arm64/` です。内部構成・設定・画像は x64 版と共通です。
- `conf/settings.toml` は、リポジトリの **`conf/settings.default.toml`**（デフォルト設定 + 記入例コメント）をリネームして同封します。
- `settings.toml` は**ユーザー固有の設定**（言語・トグル・対象ウィンドウの whitelist など）を含むため、**開発環境のものを混ぜない**こと。zip 内に `settings.default.toml` を残さないこと。
- パッケージには上記の公式資産だけをコピーします。手元で追加した画像セットや設定のバックアップは配布しません。

## 2. ビルド

Visual Studio Build Tools の MSVC C++ ツールと Windows SDK が必要です。x64 ホストから
Arm64 版を作る場合は、Visual Studio Installer で **ARM64/ARM64EC ビルドツール**も追加します。

```powershell
rustup target add aarch64-pc-windows-msvc
cargo build --locked --release --target aarch64-pc-windows-msvc
```

## 3. パッケージ（zip 作成）

```powershell
.\scripts\package.ps1 -Architecture x64
.\scripts\package.ps1 -Architecture arm64
```

出力は `target/package/` の `*-win64.zip` と `*-win-arm64.zip` および各 SHA256。
通常は今回 Cargo がビルドした exe を使います。`-SkipBuild` は Cargo の出力先（`CARGO_TARGET_DIR` 等を反映）の
`<target>/release/shimeji.exe`、CPU 指定省略時は `release/shimeji.exe` を使います。
ZIP 名の CPU は PE ヘッダーで、版は `Cargo.toml` と exe の `FileVersion` で照合します。
`-Version` は期待する版の指定で、古い exe の版名を付け替えるオプションではありません。

## 4. 動作確認

- zip を**空のフォルダ**に展開 → `shimeji.exe` を実行 → トレイ常駐・しめじの表示を確認。
- 対応する Windows 上で `cargo test --locked --release --target x86_64-pc-windows-msvc` または
  `cargo test --locked --release --target aarch64-pc-windows-msvc` を実行します。比較テストは同じ画面・カーソル入力・乱数で
  24 tick の行動名・座標・左右の向き・画像名が x64 の記録と一致することを確認します。
- しめじを終了した状態で `.\scripts\smoke-windows.ps1 -ExePath <展開したshimeji.exe>` を実行すると、
  表示窓の移動、同じ矩形内でしめじに当たる点と検証用の背景窓に届く点、直接送った右クリックイベントでのメニュー表示を確認して
  テストプロセスを終了します。他のアプリに当たった点は透過の証拠にしません。透過の見え方、実際の
  ドラッグ・解放、トレイからの一時停止・再開はデスクトップでも確認してください。
- 展開先の `conf/settings.toml` がデフォルトで存在し、`conf/settings.default.toml` が無いことを確認。
- `conf/settings.toml` を削除して再起動すると、既定設定で再生成されることも確認できます。

## 5. GitHub Release の手順

1. リポジトリ → **Releases** → 「Draft a new release」
2. **Tag**: 検証したコミットに `Cargo.toml` の版と一致するタグを付ける。変更したバイナリで既存リリースを上書きしない
3. **Title**: タグと同じ版名
4. **説明欄**: 下のテンプレートに検証済みの CPU だけを記載
5. 配布する各 zip の SHA256 を実機で検証した zip と照合してから、zip と対応する `.sha256.txt` を添付 → **Publish release**

## 6. Release 説明文テンプレート（コピペ用）

````markdown
Windows 用デスクトップマスコット「しめじ」の Rust 実装です。

## ダウンロード

- Intel / AMD の Windows: `buna-shimeji-v0.1.4-win64.zip`
- Arm64 の Windows: `buna-shimeji-v0.1.4-win-arm64.zip`

## 使い方

1. zip を好きなフォルダに展開する
2. `shimeji.exe` を実行する
   - `shimeji.exe` と同じフォルダに `conf/` と `img/` が必要です（フォルダ構成は変えないでください）
3. タスクトレイのアイコンから操作（呼ぶ / 一時停止 / Dismiss All など）

## インストール不要・レジストリを変更しません

- インストール作業は不要です。zip を展開して実行するだけです。
- **レジストリは変更しません。** 設定は exe と同じフォルダの `conf/settings.toml` に保存されます。
- アンインストールはフォルダごと削除するだけです。

## 初回起動時の注意

- 「Windows によって PC が保護されました」と表示される場合があります。これはコード署名がないためで、「詳細情報」→「実行」で起動できます。
- ウイルス対策ソフトが誤検知することがあります（画面に重ねて描画する性質上、ヒューリスティック検知されやすいため）。ソースコードは公開しているので確認できます。

## 動作環境

- x64: Windows 10 / 11、Arm64: Windows 11 on Arm

## 既知の制限

- macOS / Linux は非対応です
- 長時間の連続起動は未検証です

## ライセンス

BSD-3-Clause（詳細は同梱の LICENSE を参照）

## ファイルの整合性

各 ZIP の SHA256 は、同名の `.zip.sha256.txt` を参照してください。
````

## 7. メンテナ向け補足

- `conf/settings.default.toml` は、アプリが初回起動時に生成する `settings.toml`（`Settings::create_default_if_missing`・`src/tray.rs`）と**同じ内容**に保ってください。デフォルト値（言語・トグル・scale など）を変更した場合は、このテンプレートも更新します。
- コード署名は未導入のため SmartScreen 警告が出ます。警告を消すには有料のコード署名証明書が必要です（現状は見送り）。
- 追加ランタイム依存を最小化したい場合は、完全静的リンクでビルドできます。クリーンな Windows 環境での動作確認を推奨します。

  ```powershell
  $env:RUSTFLAGS = "-C target-feature=+crt-static"
  cargo build --release
  ```
