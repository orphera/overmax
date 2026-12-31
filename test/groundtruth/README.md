# 정답 라벨 (ground truth)

Overmax 판독기를 검증하기 위한 정답 라벨 세트다. **라벨 형식 명세는 [`overmax-groundtruth` 크레이트 문서](../../rust/overmax_groundtruth/README.md)에 있다.** 이 문서는 Overmax에서 라벨을 쓰는 방법만 다룬다.

## 이미지

이미지는 저장소에 넣지 않는다. 라벨의 `file`은 이미지 루트 기준 경로이며, Overmax에서는 `scratch/`(gitignore)를 이미지 루트로 쓴다. 해시가 맞는 이미지가 없으면 해당 샘플은 건너뛴다.

## 세트

| 파일 | 내용 | 이미지 위치 |
|---|---|---|
| `auto_failures.jsonl` | 2026-07에 앱이 자동 저장한 판독 실패 ROI 크롭 354장. 현재 판독기의 회귀 세트 | `scratch/auto_failures/` |
| `songselect_screenshots.jsonl` | 선곡 화면 스크린샷에서 `crop_rois`로 자른 rate/score 크롭 146장 (중복 제거) | `scratch/gt_crops/` |

- `traps`에는 [교훈 문서](../../docs/guides/screen-recognition-lessons.md)의 ID(`"A4"` 등)를 적는다.
- 프레임 라벨의 `scene`/`mode`/`diff`에는 `overmax-core`의 `SceneType`/`Mode`/`Difficulty` 직렬화 값(`"ResultFreestyle"`, `"6B"`, `"SC"`)을 적는다.

## 도구

스크린샷에서 ROI 크롭 만들기 (`Freestyle` 또는 `OpenMatch`):

```
cargo run -p overmax-tools --bin crop_rois -- Freestyle scratch/gt_crops scratch/freestyle_songselect
```

판독기 출력으로 라벨 초안 만들기 (초안은 정답이 아니다. 사람이 검토한 뒤에 세트에 넣는다):

```
cargo run -p overmax-tools --bin verify_groundtruth -- --draft scratch/gt_crops scratch > draft.jsonl
```

판독기와 라벨 대조 (ROI 라벨 중 `*_rate` / `*_score`만 검사). 점수 판독기는 `0`을 읽지 않으므로, 점수의 `zero` 라벨은 "읽지 못함"이 정답이다:

```
cargo run -p overmax-tools --bin verify_groundtruth -- test/groundtruth/auto_failures.jsonl scratch
```

회색조 방식별 글자 분리 측정 (판독기를 쓰지 않음):

```
cargo run -p overmax-groundtruth --example measure_luma -- test/groundtruth/auto_failures.jsonl scratch
```

검사하지 못한 이미지가 있으면 종료 코드가 1이다. 틀린 판독은 종료 코드에 넣지 않는다.

스크린샷을 감지 파이프라인 전체에 넣어 보기 (라벨 없이, 앱이 무엇으로 읽는지 확인):

```
cargo run --release -p overmax-tools --bin verify_pipeline -- scratch/freestyle_songselect > scratch/result.txt
```
