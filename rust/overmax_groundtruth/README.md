# overmax-groundtruth

화면 판독 도구(게임 화면의 숫자·글자·상태를 읽는 코드)를 검증하기 위한 정답 라벨 형식과 로더다. 게임 종류와 무관하며 Overmax 밖에서 그대로 쓸 수 있다.

- 라벨은 JSONL 한 줄에 샘플 하나다. **이미지는 라벨과 함께 배포하지 않는다.** 이미지는 각자 가진 캡처를 쓰고, 라벨과는 SHA-256으로 연결한다. 그래서 스크린샷을 공개하지 않고도 라벨과 검증 방법을 공유할 수 있다.
- 판독값은 `value` / `zero` / `absent` / `illegible` 상태를 명시한다. "못 읽음"과 "0"과 "라벨 안 함"이 섞이지 않게 하기 위한 형식이다.

```toml
[dependencies]
overmax-groundtruth = { git = "https://github.com/orphera/overmax", package = "overmax-groundtruth" }
```

```rust
use overmax_groundtruth::{expected_observation, is_correct, parse_line, LabelKind, Observed};

let label = parse_line(
    r#"{"schema":1,"sha256":"ab","file":"crops/a.png","roi":"rate","reading":{"state":"value","text":"99.95%"}}"#,
)
.unwrap();
let LabelKind::Roi(roi) = label.kind else { unreachable!() };

// 판독기 출력을 Observed로 바꿔 라벨과 비교한다.
let expected = expected_observation(&roi.reading).unwrap();
assert!(is_correct(expected, Observed::Number(99.95), 0.005));
assert!(!is_correct(expected, Observed::Unreadable, 0.005));
```

## API

| 항목 | 설명 |
|---|---|
| `parse_line`, `parse_jsonl` | 라벨 한 줄 / 파일 전체를 파싱한다. 오류는 줄 번호(1부터)와 함께 돌려준다 |
| `resolve(labels, image_root)` | 라벨의 `file`을 이미지 루트에서 찾아 SHA-256이 맞는 것만 `found`에 넣는다. 없는 것(`missing`)과 해시가 다른 것(`hash_mismatch`)은 따로 센다 |
| `Observed` | 판독기 출력의 공통 형태: `Number(f64)` / `Zero` / `Unreadable` |
| `expected_observation(reading)` | 라벨이 기대하는 `Observed`. `value`의 글자는 끝의 `%`를 떼고 숫자로 해석한다. `absent`·`illegible`은 `Unreadable`이 정답이다 |
| `is_correct(expected, got, tolerance)` | 상태가 같고, 값이면 `tolerance` 안에서 같을 때 정답 |
| `sha256_hex(bytes)` | 라벨에 적을 해시 계산 |

## 라벨 형식 (schema 1)

### 파일

- 세트마다 JSONL 파일 하나를 둔다. 한 줄이 샘플 하나이며, 빈 줄은 무시한다.
- `file`은 이미지 루트 기준 상대 경로다. 이미지 루트는 검증 도구를 실행할 때 지정한다.

### 공통 필드

| 필드 | 필수 | 설명 |
|---|---|---|
| `schema` | O | 형식 버전. 현재 `1`. 다른 값은 파싱 오류다 |
| `sha256` | O | 이미지 파일 바이트의 SHA-256 (hex, 대소문자 무관) |
| `file` | O | 이미지 루트 기준 상대 경로 |
| `traps` | | 이 샘플이 해당하는 알려진 함정의 ID 목록. ID 체계는 사용하는 쪽이 정한다 (Overmax는 [교훈 문서](https://github.com/orphera/overmax/blob/main/docs/guides/screen-recognition-lessons.md)의 `"A4"` 같은 ID를 쓴다) |
| `note` | | 자유 메모 |

### 판독값 (`reading`)

필드를 **생략하면 "라벨을 붙이지 않음"**이고 검증에서 제외된다. 값이 있으면 상태를 명시한다.

| `state` | 뜻 | 정답 `Observed` |
|---|---|---|
| `value` | 읽을 수 있는 값이 있다. `text`에 **화면에 보이는 글자 그대로** 적는다 (예: `"98.12%"`, `"987654"`). 해석한 숫자가 아니라 글자를 적어야 파서까지 검증된다 | `Number` |
| `zero` | `0.00%`, `0`처럼 0이 표시되어 있다 | `Zero` |
| `absent` | 이 화면·영역에 해당 표시가 없다 | `Unreadable` |
| `illegible` | 사람이 봐도 읽을 수 없다 (전환 중, 가려짐, 너무 어두움 등) | `Unreadable` |

```json
{"state":"value","text":"99.95%"}
{"state":"zero"}
```

### ROI 라벨 (영역 크롭 이미지)

`roi` 필드가 있으면 ROI 라벨이다.

```json
{"schema":1,"sha256":"…","file":"crops/1783412848282_freestyle_rate.png","roi":"freestyle_rate","reading":{"state":"value","text":"99.95%"},"traps":["A4"]}
```

| 필드 | 필수 | 설명 |
|---|---|---|
| `roi` | O | 영역 이름. 이름 체계는 사용하는 쪽이 정한다 |
| `reading` | O | 판독값 |

### 프레임 라벨 (전체 화면)

`roi` 필드가 없으면 프레임 라벨이다. 장면·모드·난이도 같은 값은 게임마다 다르므로 **문자열 그대로** 받는다. 게임별 enum으로 바꾸는 것은 호출하는 쪽의 일이다.

```json
{"schema":1,"sha256":"…","file":"results/20260701164242_1.jpg","source":{"origin":"own","capture":"steam_screenshot","hdr":false},"scene":"ResultFreestyle","song_id":123,"mode":"6B","diff":"SC","rate":{"state":"value","text":"98.12%"},"max_combo":true}
```

| 필드 | 필수 | 설명 |
|---|---|---|
| `scene` | O | 장면 이름 (예: Overmax의 `Freestyle`, `ResultFreestyle`, `Gameplay`) |
| `source.origin` | | `own`(본인 캡처) / `contributed`(외부 제공, 재배포 불가 표시) |
| `source.capture` | | 캡처 경로 (예: `steam_screenshot`, `gdi`, `dxgi`, `dxgi_hdr`, `portal`) |
| `source.hdr` | | HDR 화면 여부 |
| `song_id` | | 곡 ID (정수) |
| `mode` / `diff` | | 모드·난이도 문자열 (예: `"6B"` / `"SC"`) |
| `rate` / `score` | | 판독값 |
| `max_combo` | | 콤보 표시 여부 |

`scene` 외의 필드를 생략하면 "라벨 안 함"이며 검증에서 제외된다.

## 예제: `measure_luma`

```text
cargo run -p overmax-groundtruth --example measure_luma -- [--csv] <labels.jsonl> [이미지 루트]
```

판독기 없이, 회색조 변환 방식(평균, `max(R,G,B)`, 채도, `max − min/2`)별로 전역 대비 이진화 → 열 투영 분할을 거친 글자 수가 라벨 글자 수와 맞는지 센다. "글자가 배경에서 분리되는가"의 하한 지표이며, 크롭마다 방식을 고르는 규칙의 근거(채도 높은 픽셀 비율의 집단별 분포)도 보고한다. 파일 이름은 `<숫자>_<roi>.png`가 아니어도 되며 라벨의 `value`/`zero` ROI 라벨만 측정한다.
