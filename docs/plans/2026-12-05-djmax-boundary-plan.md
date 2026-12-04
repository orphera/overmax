# DJMAX 전용 코드 경계 분리 계획 (TASKS 13.4)

> 대상: `overmax-frame`, `overmax-capture` (재사용 후보 크레이트)
> 목표: 두 크레이트에서 DJMAX 전용 코드를 빼고, `overmax-frame` → `overmax-core` 의존을 끊는다. **동작 불변.**

---

## 1. 현재 상태

| 위치 | DJMAX 전용 항목 | 문제 |
|---|---|---|
| `overmax_frame/src/atlas_layout.rs` (약 1,000줄) | `ATLAS_SLOTS` 52개 슬롯 표(씬·이름·원본 좌표·아틀라스 좌표), `follows_result_panel`, `result_panel_right_dx`, `atlas_src_rects_for_side`, `build_virtual_atlas*` | `SceneType`·`PanelSide` 때문에 `overmax-frame`이 앱 전용 `overmax-core`에 의존 |
| `overmax_capture/src/windows/capture/dxgi.rs` | `ATLAS_SLOTS`·`ATLAS_WIDTH/HEIGHT`를 직접 읽어 슬롯을 복사 | 캡처가 DJMAX 슬롯 표를 컴파일 타임에 알고 있음 (`overmax-frame` 경유로 `overmax-core`에 간접 의존) |

GPU 아틀라스 복사 동작 자체("화면의 여러 사각형을 작은 텍스처 한 장에 모아 받는다")는 게임과 무관하다. DJMAX에 묶인 것은 **어떤 사각형을 어디에 놓을지 정한 표**뿐이다.

## 2. 방향

복사 **장치**는 재사용 크레이트에 범용으로 남기고, 복사 **표**는 DJMAX 쪽(`overmax-detect`)으로 옮긴다.

- `overmax-frame`: 범용 타입 `AtlasCopy { src, dst }`와 `AtlasLayout { width, height, copies }`, 범용 CPU 구현 `build_atlas(frame, &layout)`만 둔다.
- `overmax-capture`: `ATLAS_SLOTS` 대신 실행 중에 받은 `AtlasLayout`대로 복사한다. 텍스처 크기도 레이아웃에서 읽는다.
- `overmax-detect`: DJMAX 슬롯 표와 패널 이동 로직을 소유하고, 패널 쪽별 `AtlasLayout`을 만들어 준다. (아틀라스 해석기 `atlas_translator.rs`도 이미 여기 있다.)
- `overmax-engine`: 시작할 때와 패널 쪽이 바뀔 때 detect가 만든 레이아웃을 캡처에 넘긴다. 이번 #46 작업의 `AtlasSrcRects` 전달 경로를 이 방식으로 일반화한다.

feature 게이트안(아틀라스 모드를 `djmax-atlas` feature 뒤로)은 택하지 않는다. 코드가 재사용 크레이트 안에 그대로 남고, feature 조합별 빌드·테스트 부담만 생기기 때문이다.

## 3. 단계 (커밋 단위)

1. **frame: 범용 아틀라스 타입과 CPU 구현 추가** — `AtlasCopy`, `AtlasLayout`, `build_atlas`. 기존 `build_virtual_atlas*`는 이걸 호출하도록만 바꾼다. 동작 불변.
2. **capture: 실행 중 레이아웃으로 복사** — `set_atlas_src_rects`를 `set_atlas_layout(AtlasLayout)`로 바꾸고, `copy_slots_to_atlas`·`copy_atlas_to_buffer`·스테이징 텍스처 생성이 레이아웃의 크기·복사 목록을 쓰도록 한다. 레이아웃이 바뀔 때만 텍스처를 다시 만들고, 매 프레임 할당은 하지 않는다. 엔진은 이 단계에서 아직 frame의 슬롯 표로 레이아웃을 만든다.
3. **detect로 슬롯 표 이동** — `atlas_layout.rs`의 DJMAX 표와 패널 이동 로직을 `overmax-detect`로 옮기고, 엔진·`verify_pipeline`·테스트의 import를 바꾼다. 코드 이동만 하는 커밋.
4. **frame의 core 의존 제거** — `overmax-frame/Cargo.toml`에서 `overmax-core`를 지운다.
5. **문서 갱신** — `overmax_frame`·`overmax_capture` 크레이트 문서의 "DJMAX 전용 항목" 절, [module-contracts.md §6](../guides/module-contracts.md#6-재사용-가능한-크레이트) 표, [workspace_and_reuse.md](../decisions/workspace_and_reuse.md) Decision Log, `TASKS.md` 13.4.

`examples/` 추가(13.4의 다른 하위 항목)는 이 작업과 별개로 진행한다.

## 4. 안정화 코드 게이트

- `copy_slots_to_atlas`의 복사 루프는 `6a7755d`(2026-09-04)에서 들어와 3개월이 지난 안정화 코드다. 수정 근거는 "현재 작업(TASKS 13.4)이 명시적으로 해당 코드 변경을 요구함"이며, 2단계에서 루프의 복사 원천만 바꾸고 복사 방식(`CopySubresourceRegion`, 핑퐁 더블 버퍼)은 건드리지 않는다.
- `atlas_layout.rs`는 2026-11-19 크레이트 분리 이후 이번 #46 작업에서만 바뀌었다.

## 5. 검증

- 단계마다: `cargo test --workspace`, `cargo clippy --all-targets`.
- 아틀라스 동일성: 기존 `test_virtual_atlas_pixel_perfect_identity`, 슬롯 표 테스트(`atlas_layout_tests.rs`), 패널 이동 테스트가 이동 후에도 그대로 통과해야 한다.
- `verify_pipeline`: 샘플 50장에서 전체 화면 캡처와 아틀라스 결과가 모두 같아야 한다 (현재 기준선: 불일치 0).
- `cargo tree -p overmax-frame`과 `cargo tree -p overmax-capture`에 `overmax-core`가 없어야 한다.
- 실제 게임(DXGI, SDR/HDR, 1080p·비-1080p Normalizer 경로): 선곡·결과 인식과 아틀라스 캡처 지연(기준 약 0.62ms)이 그대로인지 확인한다. 2단계가 실제 캡처 경로를 바꾸므로 이 단계 직후에 확인한다.

## 6. 위험

| 위험 | 대응 |
|---|---|
| 레이아웃을 받기 전 프레임 | 캡처 생성 직후 엔진이 레이아웃을 넘기기 전까지는 아틀라스를 쓰지 않고 전체 프레임 경로로 동작 (기존 `enable_gpu_atlas=false`와 같은 경로) |
| 텍스처 재생성 비용 | 크기가 바뀔 때만 재생성. DJMAX 레이아웃은 패널 쪽이 바뀌어도 크기가 같아 재생성되지 않음 |
| HDR 재생 테스트(`hdr_replay_test.rs`)의 아틀라스 좌표 의존 | 3단계에서 import만 바꾸고 좌표 값은 그대로 둔다 |
