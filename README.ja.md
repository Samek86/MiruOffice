# MiruOffice

Rust で書かれ、GPUI で描画する、読み取り専用の Microsoft Office ビューアです。

MiruOffice は Word、Excel、PowerPoint の文書を開きます。旧形式の `.doc`、
`.xls`、`.ppt` も含みます。パーサー、レイアウト、GPUI 層は別クレートです。
Tetra のようなホストは GPUI エンティティ 1 つでビューアを埋め込め、追加バイナリ
サイズ 10 MB の予算内に収まります。

名前は日本語の「見る」（*miru*）に由来します。

## 機能

- `.docx`、`.xlsx`、`.pptx`、およびマクロ有効の `.docm` / `.xlsm` / `.pptm`
  を読み取り専用で表示します。マクロは実行しません。
- 旧形式 `.doc`、`.xls`、`.ppt`（および `.dot` / `.xlt` / `.pot`）は任意の
  `legacy` 機能で開きます。既定で有効です。
- レイアウト、ディスプレイリスト、GPUI 描画。ズーム、スクロール、Excel の
  シートタブ、PowerPoint のスライド移動は埋め込みビューの内部で処理します。
- システムフォントのみ。Office エンジンもフォントパックも同梱しません。
- ファイルサイズと展開後パーツサイズに上限があります。細工された文書は
  切り詰めプレビューか、きれいなエラーになります。

## 形式

| 形式 | 拡張子 | 表示 |
| --- | --- | --- |
| Word OOXML | `.docx`, `.docm` | ページ積み |
| Excel OOXML | `.xlsx`, `.xlsm` | シートグリッドとタブ |
| PowerPoint OOXML | `.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm` | スライド表示 |
| Word 97–2003 | `.doc`, `.dot` | ページ積み（`legacy`） |
| Excel 97–2003 | `.xls`, `.xlt` | シートグリッドとタブ（`legacy`） |
| PowerPoint 97–2003 | `.ppt`, `.pps`, `.pot` | スライド表示（`legacy`） |

`.xlsb` は認識したうえで拒否します。パスワード保護されたパッケージ（OOXML を
包む OLE）も拒否します。`.dotx`、`.dotm`、`.xltx`、`.xltm` は現在の拡張子表に
ありません。

## 埋め込み

`miruoffice-gpui` をリンクし、ホストが既に使っている `gpui-pre` スナップショット
（`=0.3.14`）に合わせます。ホストはエンティティを 1 つ埋め込みます。

```rust,no_run
use gpui::{prelude::*, Context, IntoElement, ParentElement, Render, Styled, Window, div};
use miruoffice_gpui::open_document;

struct Preview {
    office: gpui::Entity<miruoffice_gpui::OfficeView>,
}

impl Preview {
    fn open(bytes: Vec<u8>, name: &str, cx: &mut Context<Self>) -> Result<Self, String> {
        Ok(Self {
            office: open_document(bytes, name, cx)?,
        })
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.office.clone())
    }
}
```

`open_document` は拡張子とコンテナのマジックから形式を判定し、コアのサイズ上限を
適用し、バックグラウンドエグゼキュータで解析し、読み込み中またはエラー文言を
ビュー内に表示します。ディスプレイリストを既に持つホスト向けに、`SheetView`、
`PageView`、`SlideView` も公開したままです。

旧形式リーダーを外すには `default-features = false` を指定します。

## サイズ

Linux x86_64 で、既に `gpui-pre` 0.3.14 をリンクしている release GPUI
バイナリへの加算サイズとして測定しました。プロファイルは `opt-level = "s"`、
`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、strip。予算は 10 MB
（10,485,760 バイト）未満です。

| 構成 | バイナリ（バイト） | 空の GPUI ウィンドウとの差 |
| --- | ---: | ---: |
| 基準（空の GPUI ウィンドウ） | 14,188,376 | 0 |
| フル埋め込み（OOXML + 旧形式） | 21,406,424 | 7,218,048 |
| OOXML のみ（`legacy` オフ） | 18,991,960 | 4,803,584 |
| XLSX のみ | 16,293,576 | 2,105,200 |
| DOCX のみ | 16,982,984 | 2,794,608 |
| PPTX のみ | 16,334,168 | 2,145,792 |
| 旧形式のみ | 17,742,688 | 3,554,312 |

確認済みのフル埋め込み差分は **7,218,048 バイト**（約 6.9 MB）で、10 MB 予算
未満です。Tetra 自身の release プロファイルは `opt-level = 3` と
`strip = "debuginfo"` です。そのサイズはここでは再測定していません。

## 状態と制限

開発初期です。忠実度は Microsoft Office の出力と照合します。OOXML 273
ファイルの先頭ページ掃引は、残るパニックなしで完了しました。見た目の差は残ります。

プレビューを壊しやすい順の既知の制限:

1. Excel の 3-D グラフは 2-D の縦棒、横棒、円として描画されます。
2. WMF/EMF 画像は灰色のプレースホルダーになります。
3. 入れ子の表、浮動フレーム、一部の図の折り返しは Word と一致しません。
4. DrawingML のグラデーションは帯状になり、一部のクリップやグループ図形は矩形のままです。
5. GPUI 0.3.14 は整形済みテキストを回転できないため、回転ランは正立のままです。
6. 画像デコードは PNG、JPEG、GIF です。それ以外はプレースホルダーを描きます。
7. `.xlsb`、暗号化パッケージ、`.dotx` / `.xltx` テンプレートは開きません。
8. 旧形式 `.doc` / `.xls` / `.ppt` リーダーは実験的な投影です。
9. 単純な規則以外の条件付き書式の式は未完成です。
10. 日本語の縦書きは未完成です。ラテン文字の見出しは回転せず積み上がります。
11. 編集、マクロ、ビューア表面を超える印刷レイアウトは対象外です。

アーキテクチャは [docs/design.md](docs/design.md)、Tetra 向け配線は
[docs/tetra-handoff.md](docs/tetra-handoff.md)、借用コードは
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) を参照してください。

## ライセンス

AGPL-3.0-only。

パーサークレートは silurus（Yuki Yokotani）の
[office-open-xml-viewer](https://github.com/yukiyokotani/office-open-xml-viewer)
から取り込んでいます。MIT、コミット
`e68412edb3e58dc0422136a2fcc03f864507d3bf`。レイアウトはそのプロジェクトの
Canvas レンダラーに従います。借用した第三者コードはそれぞれのライセンスのままです。
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) を参照してください。
