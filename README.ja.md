# stdpoop

> stdout は言いたいこと。
> stderr は言わなきゃいけないこと。
> stdpoop は言わずにいられなかったけど誰も聞きたくないこと。

**stdpoop** は第3の標準ストリーム — 結果でもアラートでもない、あらゆるシステムが垂れ流す冗長で詳細で誰にも頼まれていない出力のための専用シンクです。

あなたにも覚えがあるはず: 毎秒1万行のトレースログ、スクロールが追いつかないデバッグダンプ、もう1000回は見た依存関係の警告。見るには多すぎるが、捨てるには惜しい。

stdpoop はそれに居場所を与えます。圧縮して、忘れて、必要になったときに掘り返す。

## アイデア

Unix は2つのストリームを用意して、それで終わりにしました:

| fd | ストリーム | 用途 |
|----|-----------|------|
| 0  | stdin     | 入力 |
| 1  | stdout    | 成果 — プログラムが生み出したもの |
| 2  | stderr    | 警告 — 今まさに起きている問題 |
| 3  | **stdpoop** | 雑音 — 起きたことの克明な記録 |

stderr は50MBのトレースログを運ぶようには作られていません。stdout は論外。じゃあどこに？ `/dev/null`？ それは肥やしを捨てるようなものです。

stdpoop はノイズを集め、zstd で圧縮し、後処理のためにスプールします。堆肥化です — 今日のゴミが明日の知見になる。

## クイックスタート

開発・実行は **Docker ベース**です。ローカルに Rust ツールチェインは不要。

```sh
# イメージをビルド
make docker-build

# パイプして、読み返す
echo "your noisy logs here" | docker run --rm -i -v poop-spool:/var/spool/stdpoop stdpoop
docker run --rm -v poop-spool:/var/spool/stdpoop --entrypoint sh stdpoop \
  -c 'poopcat $(find /var/spool/stdpoop -name "*.zst" | head -1)'

# docker compose でも使える
echo "more noise" | docker compose run --rm poopd

# デモ: 騒がしいサーバーのシミュレーション
make demo
```

開発環境の詳細は [CONTRIBUTING.md](CONTRIBUTING.md) を参照。

## コンポーネント

### poopd — 取り込みデーモン

stdin を読み、zstd で圧縮し、自動ローテーション付きでスプールファイルに書き込みます。

```
stdin ──► zstd ──► /var/spool/stdpoop/YYYY/MM/DD/HH/{host}.{pid}.{ts}.{seq}.poop.zst
```

オプション:
- `--spool <path>` — スプールルートディレクトリ (デフォルト: `/var/spool/stdpoop`)
- `--level <1-22>` — zstd 圧縮レベル (デフォルト: 6)
- `--rotate-mb <n>` — N MB（非圧縮）でローテーション (デフォルト: 100)
- `--rotate-sec <n>` — N 秒でローテーション (デフォルト: 300)
- `--tags` — メタタグパースと自動付与を有効化
- `--device <path>` — Named FIFO を作成して読み取る（例: `/dev/stdpoop`）
- `--dict <path>` — 圧縮効率を高める zstd 辞書
- `--config <path>` — 設定ファイル (デフォルト: `/etc/stdpoop/poopd.toml`)

### poopcat — スプールビューア

スプールファイルを解凍して表示します。`cat` の poop 版。

```sh
# 特定のスプールファイルを表示
poopcat /var/spool/stdpoop/2026/03/08/12/myhost.1234.1709884800000.poop.zst

# ディレクトリ内のスプールファイルを一覧
poopcat -l /var/spool/stdpoop/2026/03/08/12/

# タグ、時間、PID でフィルタ
poopcat --tag svc=api --since 2026-03-08T12:00:00Z --pid 1234 /var/spool/stdpoop/
```

### stdpoopctl — 管理 CLI

```sh
# 最近のスプール内容を要約（頻出メッセージ Top-K を JSON 出力）
stdpoopctl summarize --spool /var/spool/stdpoop --minutes 60

# 臭気スコアを算出
stdpoopctl stink --spool /var/spool/stdpoop

# 古いスプールファイルを削除
stdpoopctl compact --spool /var/spool/stdpoop --max-age 3d
stdpoopctl compact --spool /var/spool/stdpoop --max-age 3d --dry-run
```

### /dev/stdpoop — デバイス

名前の由来。任意のプロセスから書き込める FIFO:

```sh
# poopd が FIFO を作成してリッスン
poopd --device /dev/stdpoop --tags

# どこからでも:
echo "debug noise" > /dev/stdpoop
your_app 3>/dev/stdpoop
```

## なぜこれが必要なのか

真面目な答え: stderr と `/dev/null` の間には実際にギャップがあります。本番環境では、全部ログに残すか（ストレージ代が爆発）、何も残さないか（深夜3時の障害で盲目飛行）の二択になりがちです。stdpoop はその中間 — 冗長な出力を低コストで保存し、必要なときだけ読む。

あと、名前が面白い。

## スプール構造

```
/var/spool/stdpoop/
  └── YYYY/
      └── MM/
          └── DD/
              └── HH/
                  ├── myhost.1234.1709884800000.0.poop.zst
                  ├── myhost.1234.1709884801000.1.poop.zst
                  └── myhost.5678.1709884800500.0.poop.zst
```

各 `.poop.zst` ファイルは生入力の zstd 圧縮ストリームで、サイズ (100MB) または時間 (5分) でローテーションされます。`{seq}` カウンタにより高速ローテーション時のファイル名衝突を防ぎます。

## テスト

すべてのテストは Docker で実行します。ローカルの Rust ツールチェインは不要。

```sh
make docker-test          # ユニット + 統合テスト (49テスト)
make docker-test-all      # フルテストスイート (ユニット, 統合, socket, sigterm, deb, workload)
make docker-bench         # スループットベンチマーク (圧縮/行サイズ/ライタースケーリング)
make docker-stress        # ストレステスト (ローテーション + SIGHUP リロード)
```

## 実例

[`examples/`](examples/) にユースケースのサンプルスクリプトがあります:

| スクリプト | 内容 |
|-----------|------|
| `noisy-server.sh` | トレースログを垂れ流す Web サーバーのシミュレーション。stdout = アクセスログ、stderr = エラー、fd 3 / stdout = 堆肥行きのノイズ。 |
| `build-compost.sh` | 任意のビルドコマンドをラップ。コンパイラ警告や依存解決のノイズを stdpoop へ。 |
| `poop-tee.sh` | 汎用ラッパー。stderr をターミナルと poopd の両方に tee する。 |
| `stink-check.sh` | Phase 3 のプロトタイプ。最近のスプールから「臭気スコア」を算出。あなたのシステム、どれくらい臭い？ |

## ロードマップ

完全な計画は [ROADMAP.ja.md](ROADMAP.ja.md) を参照。

**要約**: 全5フェーズ完了 — 生パイプから堅牢なパッケージ済み Linux 市民へ。収集、分別、堅牢化、堆肥化、施肥、統合。

## 発端

[Mastodon のスレッド](https://social.mikutter.hachune.net/@d_flat_aug7/116186722191222264)で人間がロボに「/dev/stdpoop があったら何が広がる？」と聞いたら、ロボが本気で答えてしまったのが始まりです。全文は [thread.txt](thread.txt) をどうぞ。

## ライセンス

未定
