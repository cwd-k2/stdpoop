# ロードマップ

stdpoop はフェーズごとに構築されます。各フェーズは独立して実用的 — どこで止めても動くシステムが手に入ります。

メタファーは堆肥化。フェーズ1で廃棄物を集め、フェーズ2で分別し、フェーズ3で有用なものに変え、フェーズ4で肥料として出荷する。

---

## フェーズ1: 収集

*「流れる、圧縮される、読み返せる。まずはそこから。」*

最小限の実装: stdin をパイプで受け取り、zstd 圧縮してスプールに書き込む。ビューアで読み返す。

- [x] `poopd`: stdin → zstd → サイズ/時間ローテーション付きスプール
- [x] `poopcat`: スプールファイルの解凍・表示
- [x] Docker ベースのビルド・開発環境
- [x] 実例スクリプト (noisy-server, build-compost, poop-tee, stink-check)

**使い方**: `your_app 2> >(poopd)`

---

## フェーズ2: 分別 ✓

*「すべてのうんちが平等に作られているわけではない。」*

ストリームに構造を与えます。メッセージにメタデータをタグ付けし、ルールでルーティングし、不要なものを弾く。

- [x] `stdpoop-core` 共有ライブラリ: タグ、ルーティング、設定、レダクション、スプールレイアウト
- [x] メタタグパーサー: `#[svc=api,req=abc,lv=trace] payload`
- [x] タグ未指定時の `host`, `pid`, `ts` 自動付与
- [x] ルールエンジン: タグマッチ → `drop` / `keep` / `tee(stdout|stderr)`
- [x] 設定ファイル: `/etc/stdpoop/poopd.toml`
- [x] SIGHUP によるホットリロード
- [x] `poopcat` フィルタ: タグ、時間範囲、PID
- [x] PII レダクション: 正規表現ベースのマスクルール (`パターン → [REDACTED]`)
- [x] `/dev/stdpoop` サポート: Named FIFO (`poopd --device /dev/stdpoop`)

**何が得られるか**: きめ細かな制御。本番ではトレースを捨て、開発では残す。サービス、リクエストID、重要度でフィルタ。任意のプロセスから `/dev/stdpoop` に直接書き込み可能。

---

## フェーズ2.5: 堅牢化 ✓

*「ヒビの入った容器では堆肥化できない。」*

- [x] SIGTERM graceful shutdown: zstd フレーム完了してから終了
- [x] SIGHUP リロード: Router/Redactor を再構築
- [x] タグ値エスケープ: `,` `]` `\` のバックスラッシュエスケープ
- [x] ENOSPC 耐性: ディスク満杯時は行をドロップし、回復を試行
- [x] タイムスタンプ精度: ミリ秒精度で統一
- [x] 圧縮レベルバリデーション、スプールパス二重ネストバグ修正
- [x] 統合テスト、clippy clean、Docker SIGTERM スモークテスト

### ドメイン知識ハードニング

- [x] **Redactor 優雅な劣化**: 不正な正規表現パターンは警告を出してスキップ — 全体を落とすより部分的なレダクションが安全
- [x] **スプールファイル名衝突**: ミリ秒精度タイムスタンプが高速ローテーション時に衝突。シーケンスカウンタで修正: `{host}.{pid}.{ts_ms}.{seq}.poop.zst`
- [x] **SIGTERM パイプバッファドレイン**: シャットダウン後に入力 fd を `O_NONBLOCK` に切り替え、カーネルパイプバッファの残存データを読み切ってから zstd フレームを完了
- [x] **SIGPIPE ハンドリング**: `SIG_IGN` 明示設定。tee-to-stdout で壊れたパイプに書き込んでもクラッシュしない
- [x] **FIFO パーミッション**: `0o622` (オーナー rw、グループ/その他は書き込みのみ) — stderr と同じマルチユーザー書き込みセマンティクス
- [x] **SIGHUP 辞書リロード**: CLI の `--dict` が設定ファイルの値より優先
- [x] **タグ改行インジェクション**: タグ値の `\n` と `\r` をエスケープし、行ベースフォーマットの整合性を保持

### テスト

- [x] スループットベンチマーク: 圧縮レベル、行サイズ、マルチライター FIFO スケーリング (`make docker-bench`)
- [x] ストレステスト: 負荷下ローテーション、持続的書き込み中の SIGHUP リロード (`make docker-stress`)
- [x] 統合テスト: ローテーションファイル生成、不正パターン付きレダクション (8テスト `poopd/tests/`)

---

## フェーズ3: 堆肥化 ✓

*「廃棄物を知見に変える。」*

スプールを分析し、パターンを見つけ、いつもより臭いときにアラートを上げる。

- [x] `stdpoopctl summarize`: パターン正規化によるメッセージ頻度分析
- [x] `stdpoopctl stink`: 臭気スコア算出 (`発生量 × エラー密度 × 新規率`)
- [x] `stdpoopctl compact`: スプールのエイジングとクリーンアップ
- [x] Webhook アラート連携: `stdpoopctl stink --alert` (curl で Slack 互換 JSON を POST)
- [x] タグ値レダクション: PII がタグ値に漏れるのを防止
- [x] MinHash/LSH による類似メッセージクラスタリング: `stdpoopctl summarize --cluster`
- [x] Count-Min Sketch による頻度推定: `stdpoopctl summarize --sketch` (有界メモリ TopK)

**何が得られるか**: スプールは単なるアーカイブではなく、シグナルになります。臭気スコアが「いつもより腐敗が速い」ことを教えてくれます。

---

## フェーズ4: 施肥 ✓

*「良質な肥料を出荷する。」*

処理済みデータを外部システムに送出し、ネイティブ統合のための SDK を提供する。

- [x] シッパー: S3, syslog, command バックエンド (`aws`/`logger`/`sh -c` にシェルアウト)
- [x] 辞書学習 zstd 圧縮: `stdpoopctl train-dict`、`poopd --dict`、`poopcat --dict`
- [x] `stdpoopctl ship` コマンド: `--backend`、`--delete`、`--dry-run`; `[ship]` TOML セクション
- [x] プリロードライブラリ (`libstdpoop`): C 実装、`LD_PRELOAD`/`DYLD_INSERT_LIBRARIES` で fd 3 の write(2) を tee
- [x] 言語 SDK: Python (`sdk/python/stdpoop.py`) と Go (`sdk/go/`) — タグフォーマッタ + ライター

**何が得られるか**: stdpoop が完全なパイプラインになります。収集、分別、分析、出荷。すべてうんちを介して。

---

## フェーズ5: 統合 ✓

*「庭に植える。」*

stdpoop を Linux 市民にする。`apt install stdpoop` で全部入る。systemd が管理する。`/dev/stdpoop` が現れる。使うかどうかは選択。

### systemd

- [x] `poopd.service`: ハードニング付きメインデーモン (NoNewPrivileges, ProtectSystem=strict)
- [x] `poopd.socket`: `ListenFIFO=/dev/stdpoop` — socket activation でデーモン起動前から FIFO が存在
- [x] `poopd@.service`: アプリケーションごとのテンプレートユニット
- [x] `stdpoop-compact.timer` + `.service`: 日次スプール掃除
- [x] poopd の socket activation 対応: `LISTEN_FDS`/`LISTEN_PID` を検出して継承 fd を使用

### システム統合

- [x] `tmpfiles.d/stdpoop.conf`: 起動時に `/var/spool/stdpoop`、`/run/stdpoop`、`/etc/stdpoop` を作成
- [x] `sysusers.d/stdpoop.conf`: `stdpoop` システムユーザ/グループを作成
- [x] `/etc/default/stdpoop`: `$POOPD_OPTS` による環境変数オーバーライド
- [x] `/etc/profile.d/stdpoop.sh`: シェル関数 `stdpoop "message"` を提供

### パッケージング

- [x] `cargo-deb` メタデータ: 全バイナリ + systemd ユニット + 設定ファイルを1つの `.deb` に
- [x] Debian メンテナスクリプト: `postinst`/`prerm`
- [x] `stdpoopctl completions`: bash/zsh/fish 補完を `clap_complete` で生成

**何が得られるか**: `apt install stdpoop && systemctl enable --now poopd.socket` — それだけ。`/dev/stdpoop` が現れ、どのプロセスからも書き込める。スプールは自動で掃除される。使うかどうかは選択であり、強制ではない。

---

## `/dev/stdpoop` — デバイス

名前の由来。任意のプロセスから書き込めるキャラクタデバイス（または FIFO）。

```sh
# poopd が FIFO を作成してリッスン
poopd --device /dev/stdpoop

# 任意のプロセスから書き込める
echo "debug noise" > /dev/stdpoop
your_app 3>/dev/stdpoop
```

| 実装方式 | 方法 | トレードオフ |
|---------|------|------------|
| **Named FIFO** (現在) | `mkfifo /dev/stdpoop`, poopd が読む | シンプル。PIPE_BUF (4KB) 以下の write はアトミック |
| **CUSE** (将来) | ユーザースペースのキャラクタデバイス | 本物のデバイスセマンティクス。`/dev/cuse` が必要 |
| **カーネルモジュール** (理想) | `misc_register()` | 最大の正統性。最大の保守負荷 |

---

## Non-Goals

stdpoop が意図的にやらないこと:

- **ログアグリゲーターの代替。** Datadog, Loki, ELK は既にあります。stdpoop はその下の層を扱います。
- **リアルタイムストリーミング。** stdpoop はバッチファースト。サブ秒のログテーリングが必要なら stderr を。
- **データベースになること。** スプールは追記専用、時間パーティション、一時的。`poopcat` で検索してください。
