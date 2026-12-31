# Workspace & Crate Reuse Decision Log

워크스페이스 크레이트를 Overmax 바깥(다른 도구, 다른 게임용 프로젝트, AI 에이전트가 만드는 신규 프로젝트)에서 재사용하는 방식에 관한 결정을 기록한다.

---

## 📋 Decision History

| 날짜 | 결정 | 이유 | 참조 |
|:---|:---|:---|:---|
| 2026-11-20 | crates.io 배포는 하지 않고, git 의존성 재사용만 지원 대상으로 둔다 | 외부 사용자가 아직 없고 독립 버저닝 비용(크레이트별 semver 관리, 릴리즈 동기화)을 감당할 이유가 없음. 재사용 요구는 `git = "..."` + `package = "overmax-capture"` 형태로 충분히 충족됨 | [module-contracts.md §6](../guides/module-contracts.md#6-재사용-가능한-크레이트) |
| 2026-11-20 | 재사용 후보를 `overmax_cv` / `overmax-frame` / `overmax-capture` 3개로 한정하고, 나머지 크레이트는 `publish = false`로 앱 전용임을 명시한다 | 에이전트가 레포를 훑을 때 "가져다 써도 되는 것"과 "앱 내부 구현"을 크레이트 문서와 Cargo 메타데이터만으로 판별할 수 있게 하기 위함. core/detect/engine/data/runtime/app은 DJMAX 도메인 타입·DB·UI에 묶여 있음 | 각 크레이트 `lib.rs` 크레이트 문서 |
| 2026-11-20 | 재사용 후보 안의 DJMAX 전용 코드(아틀라스 레이아웃, `set_enable_gpu_atlas`)는 지금은 옮기지 않고 크레이트 문서에 경계만 표기한다. 분리(이동 또는 feature 게이트)와 크레이트별 `examples/`는 후속 작업으로 미룬다 | 문서·메타데이터 변경은 동작 위험이 없고, 코드 경계 변경은 안정화된 캡처/디텍션 경로를 건드리므로 별도 근거와 크레이트 단위 커밋으로 진행해야 함 | [TASKS.md 13.4](../../TASKS.md) |
| 2026-12-05 | DJMAX 아틀라스 슬롯 표를 `overmax-detect`로 옮기고, 재사용 크레이트에는 범용 `AtlasLayout`만 남긴다 (feature 게이트안은 채택하지 않음) | 아틀라스 복사 장치는 게임과 무관하고 DJMAX에 묶인 것은 슬롯 표뿐이었다. 표를 판독 크레이트(이미 아틀라스 해석기를 가짐)로 옮기고 캡처는 실행 중 받은 레이아웃대로 복사하게 해, `overmax-frame`·`overmax-capture`가 `overmax-core`에 의존하지 않게 됐다(`cargo tree`로 확인). feature 게이트는 코드가 재사용 크레이트 안에 남고 조합별 빌드 부담만 생겨 제외. 복사 방식(`CopySubresourceRegion`, 핑퐁 스테이징)은 그대로이며 레이아웃이 없으면 전체 프레임 캡처로 동작 | [계획](../plans/2026-12-05-djmax-boundary-plan.md) / [atlas.rs](../../rust/overmax_frame/src/atlas.rs) / [atlas_layout.rs](../../rust/overmax_detect/src/atlas_layout.rs) / [dxgi.rs](../../rust/overmax_capture/src/windows/capture/dxgi.rs) |
| 2026-12-06 | 정답 라벨 도구를 `overmax_app` 밖으로 꺼내, DJMAX와 무관한 라벨 형식·로더·비교 규칙과 `measure_luma`는 재사용 크레이트 `overmax-groundtruth`로, DJMAX 판독기·ROI를 쓰는 `verify_groundtruth`·`crop_rois`는 앱 전용 `overmax-tools`로 나눈다 | 재사용 크레이트는 `overmax-core`에 의존할 수 없으므로 프레임 라벨의 씬·모드·난이도를 문자열로 바꿨다(JSONL 형식은 원래 문자열이라 기존 라벨 그대로 호환). `measure_luma`는 예제로 두어 `image`를 dev-dependency로 한정했다. `load_frame`은 `crop_rois`와 `verify_pipeline`이 같은 로더를 쓰도록 `overmax-tools`로 옮기고 앱은 다시 내보낸다 | [module-contracts.md §6](../guides/module-contracts.md#6-재사용-가능한-크레이트) / [overmax_groundtruth](../../rust/overmax_groundtruth/src/lib.rs) / [overmax_tools](../../rust/overmax_tools/src/lib.rs) |
| 2026-12-30 | `verify_pipeline`을 `overmax-tools`로 옮기고 `measure_breakdown`과 `benchmark_lowres`는 지운다. 앱은 `overmax-tools`에 의존하지 않는다 (2026-12-06의 "앱은 다시 내보낸다"를 대체, 단순화 리뷰 모듈 11) | `verify_pipeline`은 앱의 코드를 쓰지 않는데 앱의 의존성 여섯 개를 붙들고 있었다. 나머지 둘은 제품 코드를 재지 않거나 결론이 난 실험이다 | [verify_pipeline.rs](../../rust/overmax_tools/src/bin/verify_pipeline.rs) |
| 2026-12-31 | `verify_pipeline`은 앱이 확정할 만큼 읽고 결과를 표준 출력 하나로 낸다. 두 검증 도구는 검사하지 못하면 1로 끝난다 (단순화 리뷰 모듈 14) | 세 번만 읽어 한 번도 확정되지 않았고, 읽지 못한 rate를 `Stable`로 적었다. 이미지가 하나도 없어도 성공으로 끝났다. 틀린 판독은 알려진 것이 있어 종료 코드에 넣지 않는다. 점수 `0`은 판독기가 읽지 않는 값이라 "읽지 못함"을 정답으로 친다 | [verify_pipeline.rs](../../rust/overmax_tools/src/bin/verify_pipeline.rs), [verify_groundtruth.rs](../../rust/overmax_tools/src/bin/verify_groundtruth.rs) |
