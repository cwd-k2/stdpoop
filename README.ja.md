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

```sh
# ビルド
cargo build --release -p poopd -p poopcat

# スプールディレクトリを準備
mkdir -p /var/spool/stdpoop

# アプリの stderr を poopd にパイプ
your_app 2> >(poopd)

# 何でもパイプできます
dmesg | poopd --spool ./my-spool

# 読み返す
poopcat /var/spool/stdpoop/2026/03/08/12/*.poop.zst
```

## コンポーネント

### poopd — 取り込みデーモン

stdin を読み、zstd で圧縮し、自動ローテーション付きでスプールファイルに書き込みます。

```
stdin ──► zstd ──► /var/spool/stdpoop/YYYY/MM/DD/HH/{host}.{pid}.{ts}.poop.zst
```

オプション:
- `--spool <path>` — スプールルートディレクトリ (デフォルト: `/var/spool/stdpoop`)
- `--level <1-22>` — zstd 圧縮レベル (デフォルト: 6)
- `--rotate-mb <n>` — N MB（非圧縮）でローテーション (デフォルト: 100)
- `--rotate-sec <n>` — N 秒でローテーション (デフォルト: 300)

### poopcat — スプールビューア

スプールファイルを解凍して表示します。`cat` の poop 版。

```sh
# 特定のスプールファイルを表示
poopcat /var/spool/stdpoop/2026/03/08/12/myhost.1234.1709884800000.poop.zst

# ディレクトリ内のスプールファイルを一覧
poopcat /var/spool/stdpoop/2026/03/08/12/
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
                  ├── myhost.1234.1709884800000.poop.zst
                  ├── myhost.1234.1709884801000.poop.zst
                  └── myhost.5678.1709884800500.poop.zst
```

各 `.poop.zst` ファイルは生入力の zstd 圧縮ストリームで、サイズ (100MB) または時間 (5分) でローテーションされます。

## ロードマップ

完全な計画は [ROADMAP.ja.md](ROADMAP.ja.md) を参照。

**要約**: 4段階で堆肥化を進めます — 生パイプから完全な肥料加工施設へ。

## 発端

[Mastodon のスレッド](https://social.mikutter.hachune.net/@d_flat_aug7/116186722191222264)で人間がロボに「/dev/stdpoop があったら何が広がる？」と聞いたら、ロボが本気で答えてしまったのが始まりです。全文は [thread.txt](thread.txt) をどうぞ。

## ライセンス

未定
