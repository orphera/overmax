# 정답 라벨 (ground truth)

인식기를 검증하기 위한 정답 라벨 형식이다. **이미지는 저장소에 넣지 않는다.** 이미지는 각자 가진 캡처(예: `scratch/`)를 쓰고, 라벨은 SHA-256으로 이미지와 연결한다. 해시가 맞는 이미지가 없으면 해당 샘플은 건너뛴다.

## 파일

- 세트마다 JSONL 파일 하나를 둔다. 한 줄이 샘플 하나다.
- `file`은 이미지 루트 기준 상대 경로다. 이미지 루트는 분석기를 실행할 때 지정한다.

## 공통 필드

| 필드 | 필수 | 설명 |
|---|---|---|
| `schema` | O | 형식 버전. 현재 `1` |
| `sha256` | O | 이미지 파일 바이트의 SHA-256 (소문자 hex) |
| `file` | O | 이미지 루트 기준 상대 경로 |
| `traps` | | 해당하는 함정. [교훈 문서](../../docs/guides/screen-recognition-lessons.md)의 ID (예: `"A4"`) |
| `note` | | 자유 메모 |

## 판독값 (`reading`)

"못 읽음"과 "0"과 "라벨 안 함"을 섞지 않기 위해 판독값은 상태를 명시한다. 필드를 **생략하면 "라벨을 붙이지 않음"**이다.

| `state` | 뜻 |
|---|---|
| `value` | 읽을 수 있는 값이 있다. `text`에 **화면에 보이는 그대로** 적는다 (예: `"98.12%"`, `"987654"`). 해석한 숫자가 아니라 글자 그대로 적어야 파서까지 검증된다 |
| `zero` | `0.00%`처럼 0이 표시되어 있다 |
| `absent` | 이 화면/영역에 해당 표시가 없다 |
| `illegible` | 사람이 봐도 읽을 수 없다 (전환 중, 가려짐 등) |

## ROI 라벨 (크롭 이미지)

`roi` 필드가 있으면 ROI 라벨이다.

```json
{"schema":1,"sha256":"…","file":"auto_failures/1783412848282_freestyle_rate.png","roi":"freestyle_rate","reading":{"state":"value","text":"99.95%"},"traps":["A4"]}
```

| 필드 | 설명 |
|---|---|
| `roi` | ROI 이름 (예: `freestyle_rate`, `open_match_score`) |
| `reading` | 판독값 |

## 프레임 라벨 (전체 화면)

`roi` 필드가 없으면 프레임 라벨이다.

```json
{"schema":1,"sha256":"…","file":"freestyle_results/20260701164242_1.jpg","source":{"origin":"own","capture":"steam_screenshot","hdr":false},"scene":"ResultFreestyle","song_id":123,"mode":"6B","diff":"SC","rate":{"state":"value","text":"98.12%"},"max_combo":true}
```

| 필드 | 설명 |
|---|---|
| `source.origin` | `own`(본인 캡처) / `contributed`(외부 제공) |
| `source.capture` | 캡처 경로 (예: `steam_screenshot`, `gdi`, `dxgi`, `dxgi_hdr`, `portal`) |
| `source.hdr` | HDR 화면 여부 |
| `scene` | `SceneType` 직렬화 값 (예: `Freestyle`, `ResultFreestyle`, `Gameplay`) |
| `song_id` | 곡 ID |
| `mode` / `diff` | `"4B"`… / `"NM"`… |
| `rate` / `score` | 판독값 |
| `max_combo` | MAX COMBO 표시 여부 |

`scene`을 제외한 필드는 모두 선택이다. 생략은 "라벨 안 함"이며 검증에서 제외된다.

## 검증 실행

```
cargo run -p overmax-tools --bin verify_groundtruth -- test/groundtruth/auto_failures.jsonl scratch
```

현재는 ROI 라벨 중 `*_rate` / `*_score` 영역만 검사한다. ROI별 정답 수와 기대 상태 → 판독 상태 혼동표를 출력하고, 이미지 없음·해시 불일치·미지원 라벨은 건너뛴 수로 보고한다.

## 회색조 방식 측정

```
cargo run -p overmax-groundtruth --example measure_luma -- test/groundtruth/auto_failures.jsonl scratch
```

판독기(템플릿·임계값 규칙)를 쓰지 않고, 회색조 변환 방식별로 전역 대비 이진화 → 열 투영 분할을 거친 글자 수가 라벨 글자 수와 맞는지 센다. 판독 정확도가 아니라 "글자가 배경에서 분리되는가"의 하한 지표다.
