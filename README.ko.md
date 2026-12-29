# MiruOffice

Rust로 작성하고 GPUI로 그리는 읽기 전용 Microsoft Office 뷰어입니다.

MiruOffice는 Word, Excel, PowerPoint 문서를 엽니다. 레거시 `.doc`, `.xls`,
`.ppt` 형식도 포함합니다. 파서, 레이아웃, GPUI 계층은 별도 크레이트입니다.
Tetra 같은 호스트는 GPUI 엔티티 하나로 뷰어를 넣을 수 있고, 추가 바이너리
크기 10 MB 예산 안에 머무릅니다.

이름은 일본어 見る(*miru*, "보다")에서 왔습니다.

## 기능

- `.docx`, `.xlsx`, `.pptx` 및 매크로 사용 `.docm` / `.xlsm` / `.pptm`을
  읽기 전용으로 표시합니다. 매크로는 실행하지 않습니다.
- 레거시 `.doc`, `.xls`, `.ppt`(및 `.dot` / `.xlt` / `.pot`)는 선택 기능
  `legacy`로 엽니다. 기본값은 켜짐입니다.
- 레이아웃, 디스플레이 리스트, GPUI 페인트. 확대/축소, 스크롤, Excel 시트 탭,
  PowerPoint 슬라이드 이동은 삽입된 뷰 안에서 처리합니다.
- 시스템 글꼴만 사용합니다. Office 엔진과 글꼴 팩은 포함하지 않습니다.
- 파일 크기와 압축 해제 파트 크기에 상한이 있습니다. 조작된 문서는 잘린
  미리 보기 또는 깨끗한 오류가 됩니다.

## 형식

| 형식 | 확장자 | 표시 |
| --- | --- | --- |
| Word OOXML | `.docx`, `.docm` | 페이지 스택 |
| Excel OOXML | `.xlsx`, `.xlsm` | 시트 격자와 탭 |
| PowerPoint OOXML | `.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm` | 슬라이드 보기 |
| Word 97–2003 | `.doc`, `.dot` | 페이지 스택 (`legacy`) |
| Excel 97–2003 | `.xls`, `.xlt` | 시트 격자와 탭 (`legacy`) |
| PowerPoint 97–2003 | `.ppt`, `.pps`, `.pot` | 슬라이드 보기 (`legacy`) |

`.xlsb`는 인식한 뒤 거부합니다. 암호로 보호된 패키지(OOXML을 감싼 OLE)도
거부합니다. `.dotx`, `.dotm`, `.xltx`, `.xltm`은 현재 확장자 표에 없습니다.

## 임베딩

`miruoffice-gpui`를 링크하고, 호스트가 이미 쓰는 `gpui-pre` 스냅샷
(`=0.3.14`)에 맞춥니다. 호스트는 엔티티 하나를 넣습니다.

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

`open_document`는 확장자와 컨테이너 매직으로 형식을 판별하고, 코어 크기
상한을 적용하고, 백그라운드 실행기에서 구문 분석하며, 로딩 또는 오류 문구를
뷰 안에 표시합니다. 디스플레이 리스트를 이미 가진 호스트를 위해 `SheetView`,
`PageView`, `SlideView`도 공개된 채로 둡니다.

레거시 리더를 끄려면 `default-features = false`를 지정합니다.

## 크기

Linux x86_64에서, 이미 `gpui-pre` 0.3.14를 링크한 release GPUI 바이너리에
더해지는 크기로 측정했습니다. 프로필은 `opt-level = "s"`, `lto = "fat"`,
`codegen-units = 1`, `panic = "abort"`, strip입니다. 예산은 10 MB
(10,485,760바이트) 미만입니다.

| 구성 | 바이너리(바이트) | 빈 GPUI 창 대비 차이 |
| --- | ---: | ---: |
| 기준(빈 GPUI 창) | 14,188,376 | 0 |
| 전체 임베드(OOXML + 레거시) | 21,406,424 | 7,218,048 |
| OOXML만 (`legacy` 끔) | 18,991,960 | 4,803,584 |
| XLSX만 | 16,293,576 | 2,105,200 |
| DOCX만 | 16,982,984 | 2,794,608 |
| PPTX만 | 16,334,168 | 2,145,792 |
| 레거시만 | 17,742,688 | 3,554,312 |

확인된 전체 임베드 차이는 **7,218,048바이트**(약 6.9 MB)이며 10 MB 예산
미만입니다. Tetra 자체 release 프로필은 `opt-level = 3`과
`strip = "debuginfo"`입니다. 그 크기는 여기서 다시 측정하지 않았습니다.

## 상태와 제한

초기 개발입니다. 충실도는 Microsoft Office 출력과 대조합니다. OOXML 273개
파일의 첫 페이지 전수 조사는 남은 패닉 없이 끝났습니다. 시각적 차이는 남아
있습니다.

미리 보기를 자주 깨뜨리는 순서로 정리한 알려진 제한:

1. Excel 3-D 차트는 2-D 세로 막대, 가로 막대, 원으로 그려집니다.
2. WMF/EMF 그림은 회색 자리 표시자가 됩니다.
3. 중첩 표, 떠 있는 프레임, 일부 그림 줄바꿈은 Word와 맞지 않습니다.
4. DrawingML 그라데이션은 띠 모양이고, 일부 클립과 그룹 도형은 직사각형으로 남습니다.
5. GPUI 0.3.14는 셰이핑된 텍스트를 회전하지 못해 회전된 런은 바로 선 채로 남습니다.
6. 이미지 디코드는 PNG, JPEG, GIF입니다. 그 외 인코딩은 자리 표시자를 그립니다.
7. `.xlsb`, 암호화된 패키지, `.dotx` / `.xltx` 서식 파일은 열지 않습니다.
8. 레거시 `.doc` / `.xls` / `.ppt` 리더는 실험적 투영입니다.
9. 단순 규칙을 넘는 조건부 서식 식은 불완전합니다.
10. 일본어 세로쓰기는 불완전합니다. 라틴 제목은 회전하지 않고 쌓입니다.
11. 편집, 매크로, 뷰어 표면을 넘는 인쇄 레이아웃은 범위 밖입니다.

아키텍처는 [docs/design.md](docs/design.md), Tetra 연결은
[docs/tetra-handoff.md](docs/tetra-handoff.md), 가져온 코드는
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)를 보십시오.

## 라이선스

AGPL-3.0-only.

파서 크레이트는 silurus(Yuki Yokotani)의
[office-open-xml-viewer](https://github.com/yukiyokotani/office-open-xml-viewer)
에서 가져왔습니다. MIT, 커밋
`e68412edb3e58dc0422136a2fcc03f864507d3bf`. 레이아웃은 그 프로젝트의 Canvas
렌더러를 따릅니다. 가져온 제3자 코드는 자체 라이선스를 유지합니다.
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)를 보십시오.
