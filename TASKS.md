# TASKS

Overmax 활성 작업 목록 및 마일스톤 로드맵입니다.  
(이전 완료 작업 목록은 [`docs/archive/tasks/TASKS_v0.4.0_archive.md`](docs/archive/tasks/TASKS_v0.4.0_archive.md)를 참조)

---

# 🚀 [Active] Milestone v0.4.1 — 외부 연동, 배포 채널 확장 & 캡처 파이프라인 혁신

## 1. 외부 연동 및 IPC 프로토콜 고도화 (IPC & Extensibility Protocol)

- [x] **1.1 내부 ➔ 외부 이벤트 스트리밍 (Event Stream Broadcast)**
  - [x] 씬 전환, 곡 변경, 플레이 상태 및 결과 확정 이벤트의 실시간 IPC 브로드캐스트 (SSE 단일 포트 트랜스포트)
- [x] **1.2 외부 ➔ 내부 호출 인터페이스 (Inbound RPC / MCP 지원)**
  - [x] 외부 도구 및 AI 에이전트 연동을 위한 호출 프로토콜 설계 (JSON-RPC 2.0 및 MCP 연동 기반)
  - [x] 현재 곡 정보 조회, 추천 목록 요청, 오버레이 상태 제어 RPC 엔드포인트 정의
- [x] **1.3 Recommend-Provider 프로토콜 통합 및 정리**
  - [x] 기존 Provider Fetch 규격(`recommend-provider-protocol.md`)을 신규 IPC/RPC 아키텍처와 일관되게 단일화 및 정리

---

## 2. 데이터 저장소 및 런타임 환경 분기 (Storage & Runtime Environment)

- [x] **2.1 데이터 경로 추상화 레이어 구축**
  - [x] Portable 모드(바이너리 상대 경로) 및 Installed/MSIX 모드(`%LOCALAPPDATA%\Overmax\`) 듀얼 경로 지원
  - [x] 사용자 설정(`settings.user.json`), 플레이 기록 DB(`cache/record.db`), 곡 메타 DB(`cache/songs.json`), 자켓 인덱스(`cache/image_index.db`)의 안전한 로드/마이그레이션 지원
- [x] **2.2 스토어 환경 자가 업데이터 분기 처리**
  - [x] MSIX 패키지 런타임 환경 감지(Win32 `GetCurrentPackageFullName` 또는 `store` feature flag)
  - [x] 스토어 패키지 실행 시 인앱 자가 업데이터(GitHub Releases 바이너리 교체) 비활성화 및 UI 처리
- [x] **2.3 저장소 경로 UI 가시화 및 폴더 열기 연동**
  - [x] 설정 창 [고급] 탭에 '저장소 및 데이터' 섹션 추가 (실행 모드 표시, 데이터 경로 확인 및 시스템 탐색기 폴더 열기 지원)

---

## 3. MSIX 패키징 및 배포 파이프라인 (MSIX Packaging & Store CI)

- [x] **3.1 Desktop Bridge 매니페스트 및 에셋 구성**
  - [x] `AppxManifest.xml` 작성 (`runFullTrust` 권한, 패키지 Identity, 타일/로고 44x44/150x150 에셋 매핑)
  - [x] MSIX 빌드/패키징 스크립트(`scripts/package-msix.ps1` 또는 `cargo-msix` / `MakeAppx` 연동) 구축 및 로컬 사이드로딩 검증
- [x] **3.2 Microsoft Store 등록 및 CI 자동화**
  - [x] Microsoft Partner Center 앱 등록 및 정책 대응 (서드파티 유틸리티 Disclaimer, 영/한 앱 설명, 스토어 스크린샷)
  - [x] GitHub Actions 릴리즈 워크플로우에 MSIX 패키지 생성 및 Store 업로드/검수 파이프라인 연동

---

## 4. 캡처 파이프라인 초고속화 (GPU ROI Atlas & Adaptive Normalization)

- [x] **4.1 컴파일 타임 아틀라스 레이아웃 & 트랜슬레이터 베이킹 (Step 1)**
  - [x] 47개 ROI(217,952 px)의 $512 \times 512$ 아틀라스 상수 배열(`pub const ATLAS_SLOTS: [AtlasSlot; 47]`) 베이킹 (`atlas_layout.rs`) — 초기 43개(240,098 px)에서 `ResultFreestyle/mode` 제거와 결과 씬 `jacket` 3→1 통합으로 32,700px를 확보해 `gp_*` 6개와 `pause_title`을 추가 (`docs/decisions/detection_pipeline.md` 2026-09-27)
  - [x] `const fn get_roi_for_scene` 기반 $O(1)$ 정적 점프 테이블 트랜슬레이터 구현 (`atlas_translator.rs`)
  - [x] 기하학적 완전성 단위 테스트: 512×512 경계 검사 및 47개 슬롯 간 상호 AABB Overlap 0건 전수 검증
- [x] **4.2 오프라인 가상 아틀라스 CPU 무손실 검증 (Step 2)**
  - [x] 1080p 프레임을 $512 \times 512$ 가상 아틀라스로 조립하는 CPU 테스트 하네스 작성
  - [x] 가상 아틀라스 경유 디텍션 결과가 기존 파이프라인과 100% 일치함을 증명 (117개 테스트셋 및 `verify_pipeline`)
- [x] **4.3 DXGI 1080p 순수 1:1 하드웨어 아틀라스 캡처 연동 (Step 3)**
  - [x] 1080p 16:9 패스트패스: Draw Call 제로, 백버퍼 ➔ $512 \times 512$ VRAM Staging `CopySubresourceRegion` 47회 직행 (< 50 µs)
  - [x] 단 1회 1MB `Map(D3D11_MAP_READ)` 전송 및 카테고리 띠(64x60) / 마진(22x96) 슬롯 확장 지원
  - [x] `settings.json` 안전 가드 플래그(`enable_gpu_atlas`) 및 예외 시 즉시 레거시 전체화면 캡처로 폴백 연동
  - [x] `RoiManager` 자동 아틀라스 어댑터 및 `DetectionPipeline` 즉시 연동 완료
- [x] **4.4 비-1080p 해상도 지원을 위한 조건부 GPU Normalizer 구현 (Step 4)**
  - [x] 1080p가 아닐 때만 선별 동작하는 조건부 Draw Quad 렌더타겟($1920 \times 1080$) 파이프라인 구축
  - [x] 16:10(Steam Deck), 21:9(울트라와이드), 1440p/4K UV Crop 및 하드웨어 Bilinear 리샘플링
  - [x] 4K 환경에서 33MB 전송 폭탄 방지 및 아틀라스 무손실 전달 검증
- [x] **4.5 자켓 64×64 GPU 프리리사이즈 & 360p/540p 초저해상도 한계 탐색 (Step 5)**
  - [x] 자켓 매칭 프로파일링: CPU 리사이즈는 1.63µs에 불과함을 실측 입증하고, 이미지 인덱스 DB 호환성을 위해 1:1 무손실 유지 결정
  - [x] 360p/540p 다운샘플링 실측 벤치마크: Rate 인식률이 100%(1080p 아틀라스) -> 89.5%(540p) -> 63.2%(360p)로 붕괴(소수점 증발)됨을 규명하여 512x512 무손실 아틀라스의 우월성 최종 입증
- [x] **4.6 핑퐁 더블 버퍼링(Double-Buffered Staging) 및 실전 인게임 실측 검증 (Step 6)**
  - [x] 512×512 Staging 텍스처 2개 교대 핑퐁 및 GPU 비동기 `Flush()` 파이프라인 완성
  - [x] 4~5ms의 `context.Map` GPU 동기화 대기 시간(스톨)을 0ms로 소거
  - [x] 실전 벤치마크 실측 검증: DXGI 캡처 지연시간 4.50ms ➔ 0.62ms(P50: 0.63ms, P95: 0.80ms)로 **-86.2% 수직 단축(7.2배 고속화)** 및 결과창 인식률 100% 달성
  - [x] **3단계 A/B/C 실측 기여도 분리 검증**: [A] main(4.50ms) ➔ [B] fullframe-db(3.17ms, -1.33ms, 34.3% 기여) ➔ [C] atlas-db(0.62ms, -2.55ms 추가, 65.7% 기여)로 분리 입증
  - [x] **리뷰어 지적사항 정밀 팩트체크**: 결과창 인식 개선(12/19 ➔ 19/19)은 캡처 지연이 아닌 커밋 `8288bf1`(숫자 1 분할 수정)의 기여이며, 초기화 스파이크 분류 노이즈 규명 완료
- [x] **4.7 Windows HDR(scRGB) 무설정 자동 감지 & 64KB 고속 LUT 역변환 (Step 7)**
  - [x] Win32 CCD API(`DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL`) 및 DXGI 1.6 `IDXGIOutput6::GetDesc1().MaxLuminance` 기반 디스플레이 피크 휘도 무설정(Zero-Config) 1:1 자동 감지
  - [x] OS SDR 슬라이더 밝기(예: 240 nits = 3.0) 적용 시 게임 백버퍼 피크 휘도(scRGB ~5.11)와의 불일치로 인한 과노출(White Clipping) 근본 원인 규명 및 95.5% 실효 타깃 화이트(`MaxLuminance / 80.0 * 0.955`, ~4.88) 스케일 자동 결정으로 100% 해결
  - [x] 1440p 다운샘플링 블러 시 '8'의 가운데 허리선이 잘려 '0'으로 오인식되던 문제 및 100만 점/소수점 분리 실패를 `binarize_by_global_contrast` 72% 대비 이진화로 완전 해결
  - [x] $O(1)$ 64KB LUT 기반 scRGB FP16 ➔ sRGB BGRA8 0.38ms 고속 역변환 및 핫루프 락 프리 캐싱
  - [x] 비-1080p GPU Normalizer 및 멀티 모니터 전환 시 아틀라스 스테이징 리셋 안정화 완료
  - [x] DXGI 1.6 `IDXGIOutput6` 기반 실시간 모니터 색역(ColorSpace) 사전 감지 및 SDR/HDR 최적 포맷 동적 분기 완성
- [x] **4.8 HDR DCI-P3 광색역 역변환 및 오픈매치 거짓 양성 완전 방어 (Step 8)**
  - [x] DJMAX 엔진 내부 렌더링 색공간(DCI-P3 D65) 역변환 행렬($\mathbf{M}_{709 \to \text{P3}}$) 및 inv_scale 사전 곱셈(나눗셈 0회) 초고속 FMA 파이프라인 구현 (<0.1ms)
  - [x] scRGB 음수 채널 클리핑에 의한 초록/청록/주황/보라 컬러바 및 광색역 자켓 색상 파괴 100% 원천 해결
  - [x] 프리스타일 결과창이 오픈매치(`ResultOpen2`)로 오판정되던 버그 완전 박멸 (결과창 6건 전건 `ResultFreestyle` 100% 인식 달성)
- [x] **4.9 Auto HDR 2-Stage 점근 숄더 역톤매핑 및 자켓 매칭 100% 정상화 (Step 9)**
  - [x] Auto HDR 이중 스케일 딜레마(고휘도 폰트 4.88 vs 중간톤 자켓 4.00) 규명 및 $C^1$ 연속 Rational Spline 점근 숄더 수식 설계
  - [x] 39개 스냅샷 전수 실측 벤치마크: 자켓 평균 유사도 0.7564 ➔ **0.8700 (+15% 상승)** 및 0.65 미만 위험군 0건 완전 박멸
  - [x] Score 1,000,000점 및 Rate 100.00% 고휘도 폰트 블룸 억제 및 전수 인식 100% 보존
  - [x] 1,025-엔트리 Fast sRGB OETF 테이블(1KB L1 캐시 상주) 결합으로 픽셀 루프 내 `powf` 연산 소거 및 초고속 변환 달성
- [x] **4.10 자켓 매칭 동적 신뢰도 결합(Dynamic Confidence Fusion) 및 단색 배경 로고 인식 정상화 (Step 10)**
  - [x] 단색 배경 로고형 자켓(예: 메이플스토리2 'The Little Adventurer', SongID 439)의 하드 양자화(Hard Binning) 경계 결함(224 경계선 단층으로 L1 diff 폭발) 원인 규명
  - [x] pHash/dHash/aHash 3종 지문 초고신뢰도(Hamming 합계 11, 93.12% 일치) 상황에서 형태 지문 가중치(0.50 ➔ 0.75)를 동적 강화하는 Dynamic Confidence Fusion 설계 및 적용
  - [x] 히스토그램 L1 정규화 분모(3072.0 ➔ 4096.0) 현실화로 조명/배경 편차에 대한 안전 완충 지대 확보
  - [x] 신규 1440p 유저 캡처 자켓 유사도 0.4656 ➔ **0.7222** (+55% 상승) 및 씬 판정(Freestyle, 4B, NM) 100% 정상화
  - [x] 기존 39개 실측 HDR 스냅샷 벤치마크: 평균 유사도 0.8689 ➔ **0.9257**, 최저 유사도 0.7890 ➔ **0.8785**로 전체 정확도 대폭 향상
- [x] **4.11 Auto HDR 2-Anchor 일반화 파이프라인 (Step 11)**
  - [x] 패널 피크 휘도(MaxLuminance) 단일 비례식의 로컬 과적합(DisplayHDR 1000 등 고휘도 패널에서 자켓 언더노출 찌그러짐) 원인 규명
  - [x] Windows SDR 콘텐츠 백색(Anchor 1: Win32 CCD `detect_monitor_sdr_white_level`, 기본값 3.0)과 패널 피크 휘도(Anchor 2: DXGI 1.6 `MaxLuminance`, 기본값 4.88)를 분리하는 2-Anchor 모델 정립
  - [x] 중간톤 선형 복원 및 무릎점을 SDR 백색 기준으로 유도($\text{scale}_{\text{mid}} = A_{\text{sdr}} \times \frac{4.0}{3.0}$, $V_{\text{knee}} = A_{\text{sdr}} \times \frac{2.2}{3.0}$)하여 임의의 피크 패널에서도 자켓 밝기 및 형태 완벽 보존
  - [x] DXGI 캡처 엔진의 `resolve_sdr_white_level`을 Win32 CCD 우선 감지 구조로 전면 개편하고, 39개 스냅샷 100% 인식 유지 및 전체 유닛 테스트 무회귀 검증 완료
- [x] **4.12 1440p/Atlas 다운스케일링 폰트 인식 안정화 (ZNCC 소프트 매칭 & MaxRGB 이진화 & Cross-Validation) (Step 12)**
  - [x] L1 SAD 매칭의 획 면적 편향으로 인한 '8' ➔ '3' 오독을 원본 휘도 보존형 ZNCC 소프트 매칭(`match_character_soft`)으로 해결
  - [x] 글자 간 틈새 복원(`x1 -= 1`)의 인접 글자 경계 오염 제거로 1,000,000점('0' ➔ '8' 오독) 및 99.95%('5' ➔ '6' 오독) 정상화
  - [x] `LumaMethod::MaxRGB` 이진화 도입으로 비MaxCombo 등 빨간색(RED) 텍스트 1/3 감쇠(대비 68) 및 세그먼트 뭉침 결함 완벽 해결(대비 223 확보)
  - [x] Rate 영역 정밀 이진 템플릿 매칭(`.` 및 `%` 보존) 및 Score-Rate Cross-Validation을 통한 상호 검증 안전망 구축
  - [x] 선곡창/오픈매치 MAX COMBO 및 PERFECT 뱃지 임계치 20.0(`BADGE_MATCH_THRESHOLD`) 일원화
  - [x] 오픈매치 사용자 실전 캡처 5종(OM_1..5) 전수 검증 통과 및 전체 165개 단위/통합 테스트 무회귀 통과


---

## 5. 다국어 및 OS 언어 자동 감지 (i18n & Locale Automation)

- [x] **5.1 OS 기본 언어셋 자동 감지 파이프라인**
  - [x] Windows: Win32 API `GetUserDefaultUILanguage()` FFI 기반 0-allocation UI 언어 감지 (`windows.rs`)
  - [x] Linux: POSIX 표준 체인(`LANGUAGE` ➔ `LC_ALL` ➔ `LC_MESSAGES` ➔ `LANG`) 환경변수 파싱 (`linux.rs`)
  - [x] 설정 기본값(`"language": "auto"`) 및 `resolve_locale` 해석기 구축
- [x] **5.2 설정 UI 3버튼 슬림화 및 서열표 비고 로케일 격리**
  - [x] 불필요한 [자동] 버튼을 제거하고 감지된 언어가 바로 활성화된 직관적 3버튼(`[한국어 | English | 日本語]`) UX 구현
  - [x] 커뮤니티 서열표의 비정형 한국어 메모(`note`)는 `Locale::Ko`에서만 표출하도록 격리하여 글로벌 플레이어 시각 노이즈 소거

---

# 🎯 [Planned] Milestone v0.5.0 — 인게임 유틸리티 및 연동 고도화 (In-game Utilities & Automation)

> 6(단축키·레인 가림막), 8(래더매치), 9(곡명 다국어), 10(감지 안정성 후속)은 정리했습니다 (10.1은 같은 날 재개해 완료). 이유와 남은 메모는 [`docs/archive/tasks/TASKS_closed_2026-11-19.md`](docs/archive/tasks/TASKS_closed_2026-11-19.md) 참조. 번호는 기존 참조 유지를 위해 재배정하지 않습니다.

## 7. 기록 수집 및 V-Archive 자동 연동 (Record Automation)

- [x] **7.1 선곡창/결과창 V-Archive 자동 업로드 지원**
  - [x] 설정 스키마 `varchive.auto_upload` (`enabled` 기본 OFF / `scope`: `result_only`·`select_and_result` / `delay_sec`: 0·3) 및 normalize 교정
  - [x] V-Archive 기록 대비 Rate +0.01 이상 또는 MAX COMBO 신규 달성 시에만 업로드 (⬆ 버튼 표시 조건과 동일)
  - [x] 안정 확정 값(곡/모드/난이도/Rate/MAX COMBO)이 `delay_sec` 동안 변하지 않을 때 업로드하는 `AutoUploadScheduler` — 값 변화·안정 이탈 시 타이머 리셋, 결과창 이탈 시 즉시 flush, 선곡창 커서 이동 시 취소, 같은 값 재시도 방지
  - [x] 즉시 모드의 결과창: MAX COMBO 확정 시 즉시, 미확정 시 최대 3초 대기 (인게임 실측에서 MAX COMBO 연출 전·후 2회 업로드 확인 후 반영)
  - [x] ⬆ 버튼 아래→위 차오름 대기 연출 (헤더 / 라이트 패널)
  - [x] 설정 창 V-Archive 탭 토글·범위·대기 시간 UI 및 ko/en/ja 문구
  - [x] 실측: 결과창 Rate 정지 → MAX COMBO 표시 간격을 디버그 로그로 측정해 3초 대기 적정성 검증
  - [x] 업로드 토스트에 곡명(길면 페이드 클립)·패턴 표기 및 디버그 로그에 곡명 포함 업로드 결과 기록
- [ ] **7.2 플레이어용 업로드 기록 로그창**
  - [x] 디버그 로그 대신 플레이어가 볼 수 있는 업로드 기록 창 (곡명 / 패턴 / Rate / MAX COMBO / 결과 / 시각) — 연속 자동 업로드 후 무엇이 올라갔는지 확인 용도 (메모리 저장, 앱 실행 중 최대 200건, 헤더 📋 버튼, 프레임리스 창, 시각은 상대 시각)
  - [x] 기록 DB 저장 (앱 재실행 후에도 유지) — `record.db`의 신규 `upload_history` 테이블 (사용자별 최근 200건), 기동 시 로드, 사용자 전환 시 재로드
- [ ] **7.3 플레이어 편의기능**
  - [x] 업로드 할 때 Rate 얼마올랐는지 표시 하도록 (업로드 토스트·동기화 목록 결과에 `(+X.XX%)` 표기, 신규 MAX COMBO 달성 시 `M` 표기, 이전 V-Archive 기록이 없는 신규 등록은 상승폭 생략)

---

## 11. app 경계 정리 — 비-UI 기능을 하위 crate로 내리기 (Linux 창 추적 분리 포함)

- 목표: overmax의 기능을 다른 프론트엔드·도구·기여자가 쉽게 가져다 쓸 수 있도록 연다. `overmax_app`은 사용자가 직접 닿는 표현 계층(View/Settings/트레이/다이얼로그)만 유지하고, 그 외 로직은 `overmax_engine` 또는 다른 하위 crate로 내린다
- 근거: 소유자 방향 + [orphera/overmax#35](https://github.com/orphera/overmax/issues/35) — 기여자가 환경별 창 추적 구현을 app을 건드리지 않고 붙일 수 있어야 함
- 제약: Windows 동작은 변경하지 않음. 한 커밋 = 한 모듈 이동, 이동 커밋은 동작 불변(내용 수정 없이 위치만), 공개 API 정리는 별도 커밋. 안정화 코드는 git blame 게이트를 따름 (AGENTS.md)
- 의존 방향: `app → runtime → data → core`, `app → engine → data`. runtime은 engine에 의존하지 않고, 하위 crate는 egui/eframe에 의존하지 않음

- [x] **11.1 app 내 비-UI 책임 목록화 및 목적지 결정**
  - [x] 후보 분류 (UI와 섞인 파일은 로직부/표현부 경계까지 표시)
    - 창 추적: `ui/linux_layer_overlay.rs`의 foreign-toplevel·output 선택부, `ui/platform/windows.rs`의 창 추적부
    - 외부 연동: `system/ipc_server.rs`, `system/transport/`
    - 업로드: `ui/auto_upload.rs`(이미 egui 무관), `ui/sync_ui.rs`의 로직부
    - 시스템: `system/steam_session*`, `system/updater/`, `system/settings_writer.rs`, `system/single_instance*`
  - [x] 항목별 목적지 결정 (`overmax_engine` / `overmax_data` / 신규 crate) — 신규 crate는 기존 crate에 두면 의존이 과해지는 경우에만 만든다
  - [x] 결정을 `docs/decisions/` 해당 도메인 문서에 기록
  - 결과: [docs/plans/2026-10-28-app-boundary-inventory.md](docs/plans/2026-10-28-app-boundary-inventory.md) — 신규 crate는 `overmax_runtime` 하나, 앱 프로세스 관리(업데이터·단일 인스턴스·데스크톱 엔트리)는 app 유지

- [x] **11.2 Linux 게임 창 위치 소스 경계 도입 (동작 불변)**
  - 범위 조정 (2026-10-28): #35의 원인은 창 추적 코드 위치가 아니라 "컴포지터 좌표의 게임 창 위치 소스 부재"이므로, 그 확장 지점만 만든다. foreign-toplevel 관찰 이동·Windows/Linux `WindowTracker` 통합은 하지 않음 — 근거는 [2026-10-28-linux-window-geometry-sources.md](docs/plans/2026-10-28-linux-window-geometry-sources.md) §4
  - [x] 창 위치·크기·포커스 정보 흐름 정리 및 환경별 위치 소스 조사 (위 문서 §1~2)
  - [x] engine `window_tracker`에 `GameGeometrySource` trait + `SharedGameGeometry` + 소스 없음 기본 구현 추가 (계약은 위 문서 §3)
  - [x] 오버레이(app)에 좌표 입구 추가: 창 모드이고 출력 이름이 일치하는 위치 값이 있을 때만 그 rect에 스냅, 없으면 기존 수동 배치 (fail-closed)
  - [x] Windows 경로는 변경하지 않음

- [x] **11.3 나머지 비-UI 모듈 순차 이동**
  - [x] `overmax_runtime` crate 생성
  - [x] 이미 egui 무관하고 단위 테스트가 있는 것부터 (`auto_upload`, `transport`/`ipc_server`, `steam_session`) + `settings_writer`
  - [x] 작업 조율 메서드(`native_app.rs`의 스캔·업로드·캐시 갱신·삭제·Steam 갱신)를 runtime 서비스로 이동 — 이때 `native_helpers`의 계정 헬퍼를 함께 data로
    - 이동: 계정 조회(`overmax_data::config::varchive_account`), 업로드 판단·후보 생성(`overmax_runtime::upload_plan`), 스캔·조회·업로드 작업(`overmax_runtime::varchive_jobs`, 결과는 `UploadOutcome`으로 반환하고 다국어 문구는 app이 조립)
    - app 유지: `poll_*`/`drain_*`, `refresh_steam_session`, `handle_auto_refresh`, `on_varchive_db_updated` — 토스트·후보 목록·상태 문구·업로드 기록 창 등 UI 공유 상태를 갱신하는 연결부. 상태 소유권을 정하는 허브 2·3단계에서 다시 검토
  - [x] UI와 섞인 파일은 로직부 분리 → 이동 순서로 별도 커밋
  - [x] 각 이동 후 `cargo test --workspace` 및 Windows 수동 확인 — 테스트는 매 커밋 Windows·Linux(WSL) 통과, 실제 앱 수동 확인 완료(2026-10-28). 확인 중 발견한 기존 버그는 [orphera/overmax#38](https://github.com/orphera/overmax/issues/38) (라이트 모드 헤더 업로드 버튼 클릭 불가)
  - [x] **런타임 허브 재설계** (`ui/native_app_recommend.rs`의 감지 결과 분배 루프 — 다른 프론트엔드가 재사용하려면 반드시 app 밖에 있어야 함)
    - [x] 1단계: 동작 불변으로 `Runtime` 구조체로 통째 이동 (호출 스레드는 현행 UI 루프 유지) — 추천 재계산은 app에 남김 (`overmax_runtime::hub`)
    - [x] 2단계: 관찰자(IPC 발행, 자동 업로드, app 스냅샷)를 `RuntimeUpdate`를 받는 읽기 전용 trait 뒤로 하나씩 분리 — `RuntimeObserver` + `IpcObserver`. 자동 업로드는 감지 출력이 없어도 매 프레임 타이머를 진행해야 해서 관찰자가 아닌 app의 프레임 tick에 둠. app 스냅샷은 `on_detection` 반환값으로 받음
    - [x] 3단계: 커밋 체인을 `SessionTracker`(세션 경계·기록 스냅샷·PB 판정) → `RecordCommit` → `DerivedState`(추천 재계산) 순서 고정 호출로 분리 — `SessionTracker` → `commit_record` (`hub.rs`). 추천 재계산은 여러 경로에서 호출되므로 `runtime::derived::recommend_for_state` 함수로 두고 app의 `refresh_overlay_data`가 부름
    - [x] 순서 불변식 유지: PB 판정은 기록 저장 전, `PlayVerified`는 DB 커밋 결과와 무관하게 발행 (`hub.rs` 테스트)
    - [x] (별도 커밋) `RecordCommit` 결과를 실패/변경 없음/갱신으로 구분 — 10.1의 `handle_verified_play` 반환값 의미 분리와 연결 (10.1 완료) (`try_handle_verified_play` 등 `try_*` API 추가, 기존 API는 호환 유지. 실패는 디버그 로그로만 노출)

- [x] **11.4 공개 계약 문서화**
  - [x] 하위 crate가 app·외부에 노출하는 API(창 geometry trait 포함)와 입출력 계약 정리
  - [x] 기여자가 통과해야 하는 테스트 명시 (Xvfb+Openbox lifecycle 게이트 포함)
  - [x] 검증 보고 양식 정의 (배포판·컴포지터·실행 방식)
  - 결과: [docs/guides/module-contracts.md](docs/guides/module-contracts.md)

- [x] **11.5 이슈 #35 답변 및 정리**
  - [x] 모듈 분리 준비 중임을 답변하고 기여 요청은 11.2 완료 후로 안내
  - [x] 이슈를 TASKS 11번 및 후속 12번 항목과 연결 후 닫기

---

## 12. 리눅스 환경에서 창모드 자동 배치 (11번 이후 후속)

- 근거: [orphera/overmax#35](https://github.com/orphera/overmax/issues/35) — 게임 창 이동·크기 변경 시 Linux 오버레이가 따라가지 않음
- 제약: 단일 Source of Truth는 `CONTEXT.md`, 지원 범위는 `docs/guides/linux-support.md`. 지원 범위 밖 환경(native Wayland, Gamescope, GNOME)은 이 작업에서 보장하지 않음
- 선행: 11.2 Linux 창 추적 분리 완료 (11.3 전체를 기다리지 않음)
- 위치: 컴포지터별 위치 소스는 11.2의 trait 구현으로 하위 crate에 둔다. app은 받은 좌표로 그리기만 한다
- 진행 순서 (2026-10-28 합의): 12.3 깨우기 경로 → 12.1 문서 → 12.4 Xvfb 게이트 → 12.2 Hyprland·Sway. 12.3 깨우기 경로는 #35 종료 코멘트에서 "먼저 준비"하기로 안내한 항목
- 개발 환경 한계: Windows + WSL Ubuntu(Wayland 컴포지터 없음). 어댑터는 IPC 응답 픽스처 단위 테스트까지만 가능, 실환경 검증·인게임 성능 측정은 불가
- 위치 소스 선택 (2026-10-30 사용자 결정): `HYPRLAND_INSTANCE_SIGNATURE` 또는 `SWAYSOCK` 중 하나가 설정되면 해당 소스를 자동 선택한다. 둘 다 있거나 둘 다 없으면 소스를 선택하지 않는다. 실제 compositor 환경 검증은 아직 남아 있다.

- [x] **12.1 지원 범위 확정 및 문서화**
  - [x] 현재 지원 조합(Proton/XWayland + wlr-layer-shell + 테두리 없는 전체화면) 기준으로 오버레이 배치 범위 명시
  - [x] 미지원 환경을 `docs/guides/linux-support.md`에 명시 (native Wayland, Gamescope, GNOME, X11 데스크톱)

- [ ] **12.2 컴포지터별 위치 소스 구현 (검증 가능한 환경부터)**
  - 기준 표·우선순위: [2026-10-28-linux-window-geometry-sources.md](docs/plans/2026-10-28-linux-window-geometry-sources.md) §2
  - [x] Hyprland IPC 소스 (`clients -j` + socket2 창/monitor add·remove 이벤트, fixture 테스트 완료; 실환경 검증 미완료)
  - [x] Sway IPC 소스 (`get_tree` + `window`/`output` 이벤트, fixture 테스트 완료; 실환경 검증 미완료)
  - [x] niri IPC 소스 — 문서 기반 event-stream adapter 및 fixture 테스트 구현; active workspace/창만 처리하고 다른 layer surface가 있으면 수동 배치로 fail-closed
  - [ ] niri 실환경 좌표 검증 — 출력 원점·배율·workspace 전환·창 이동/크기 변경 비교 (실제 검증은 niri 사용자 제보 필요)
  - [x] KWin 스크립트 geometry 신호 경로 조사 및 설치·유지보수 부담 평가 (공개 API에서 창별 변경 신호 미확인; 별도 패키징·활성화 필요, 구현은 보류)
  - [ ] 좌표 변환·배율·창 장식·workspace 전환 영향 확인, 검증 결과를 기준 표에 기록

- [x] **12.3 오버레이 위치 갱신 연결**
  - [x] 11.2의 오버레이 입구에 컴포지터별 위치 소스(하위 crate) 연결 (Hyprland/Sway 환경변수 기반 자동 선택)
  - [x] 위치 정보가 없는 환경은 현재 수동 배치 유지 (미지원·중복 추적·비활성 workspace는 fail-closed)
  - [x] 소스가 위치를 갱신할 때 오버레이를 깨우는 경로 추가 (`GameGeometrySource::start` 알림 콜백이 app repaint를 요청해 최신 스냅샷을 다시 발행)
  - [x] 위치 값으로 스냅 중일 때 `overlay_props.is_snap_manual`(창 모드면 수동으로 표시) 및 드래그 동작 정리 (창모드에서 드래그 종료 시 좌표와 `snap: manual`을 함께 저장)

- [ ] **12.4 검증 및 회귀 방지**
  - [x] Xvfb+Openbox 기반 lifecycle 게이트에 창 이동·크기 변경 시나리오 추가
  - [ ] 인게임 성능 영향 확인 (Windows 및 Linux 모두)

- [ ] **12.5 (보류) 후속 검토 항목**
  - [ ] 오버레이 포함 스크린샷 캡처 버튼 (6.1 단축키는 닫음 — 단축키 없이 검토)
  - [ ] Gamescope 외부 오버레이 경로 (실행 구성 변경 범위가 커서 별도 검토)
  - [ ] Vulkan 레이어 방식 — 프로젝트 원칙(화면 캡처·OS 창 API만 사용)과 충돌하므로 보류

---

## 13. 남은 이슈

- [x] **13.1 [orphera/overmax#38](https://github.com/orphera/overmax/issues/38) 라이트 모드 헤더에서 V-Archive 업로드 버튼이 클릭되지 않음**
  - [x] 원인: 수동 배치 드래그 영역이 오른쪽 버튼 묶음을 고정값 `45px × scale`만 제외해, 업로드 버튼이 드래그 영역에 덮임 (`lite_panel.rs`)
  - [x] 수정: 일반 모드 헤더와 같이 실제로 그려진 설정/업로드 버튼의 왼쪽 끝(`buttons_left_x`)까지만 드래그 영역으로 사용 (`drag_rect_excluding_buttons` 공유)
  - [x] 실제 앱에서 확인: 라이트 모드 + 수동 배치에서 ⬆ 클릭으로 업로드, 스냅 모드 동작 유지, 헤더 빈 곳 드래그 유지
  - [x] 후속: 헤더 오른쪽 버튼 묶음을 `HeaderButtons`로 공유해 라이트 헤더도 일반 헤더와 같은 버튼(⚙ 🔄 📋 ⬆)·크기·간격 사용
- [x] **13.2 [orphera/overmax#43](https://github.com/orphera/overmax/issues/43) 기능 모듈화**
  - 재사용에 용이하도록 overmax의 기능을 모듈화. 목표: 감지 단독 사용 · 플랫폼 분리 · 큰 파일 정리 (동작 불변)
  - 계획: [2026-11-19-modularization-plan.md](docs/plans/2026-11-19-modularization-plan.md)
  - [x] 0. 기준선 측정 ([기준선](docs/plans/2026-11-19-modularization-baseline.md))
  - [x] 1. engine 내부 순환 끊기
  - [x] 2. 감지 ↔ data 분리 (`JacketIndex`, `DetectConfig`)
  - [x] 3. crate 분리 (`overmax_frame` / `overmax_detect` / `overmax_capture`)
  - [x] 4. 공개 API 정리
  - [x] 5. 플랫폼 분리
  - [x] 6. 큰 파일 분할
  - [x] 7. 최종 검증 (기준선 비교) — 인식 109건 동일, 인게임 A/B CPU·캡처 10% 이내. Windows 수동 체크리스트 15/18 확인, 3개 보류 (오픈매치 2·3인 결과, DB 동기화 버전 갱신, 업데이트 확인)
- [x] **13.3 [orphera/overmax#44](https://github.com/orphera/overmax/issues/44) 릴리스 빌드에서 선곡·결과 화면 CPU 사용률이 높음**
  - 원인: 매 프레임 `InnerSize` → `SetWindowPos` → NVIDIA OpenGL 드라이버 스핀. `7f5df1e`에서 창 크기가 다를 때만 보내도록 수정. 선곡 화면 CPU 평균 87.4% → 6.1% (코어 1개 기준)
- [ ] **13.4 크레이트 재사용성 정리** ([결정 기록](docs/decisions/workspace_and_reuse.md))
  - [x] 재사용 후보(`overmax_cv` / `overmax-frame` / `overmax-capture`) 크레이트 문서(`//!`)와 doctest
  - [x] Cargo 메타데이터(`description`/`keywords`/`categories`/`repository`), 앱 전용 크레이트 `publish = false`
  - [x] 재사용 가능한 크레이트 표 ([module-contracts.md §6](docs/guides/module-contracts.md#6-재사용-가능한-크레이트))
  - [x] DJMAX 전용 코드 경계 분리: 슬롯 표(`atlas_layout`)를 `overmax-detect`로 이동, capture는 범용 `AtlasLayout`대로 복사, `overmax-frame`의 `overmax-core` 의존 제거 ([계획](docs/plans/2026-12-05-djmax-boundary-plan.md))
  - [ ] 경계 분리 후 실제 게임에서 아틀라스 캡처 확인 (SDR/HDR, 1080p·비-1080p, 캡처 지연)
  - [ ] 재사용 크레이트별 `examples/` (예: capture "창 제목으로 1프레임 캡처해 PNG 저장", cv "이미지 해시 비교")
- [x] **13.5 [orphera/overmax#46](https://github.com/orphera/overmax/issues/46) 기어가 오른쪽일 때 오픈매치 결과창 수집**
  - 원인: 기어가 오른쪽이면 내 결과 패널이 오른쪽에 뜨는데(2인 +980px, 1인·3인 이상 +1180px, 1080p 기준) ROI가 왼쪽 고정이라 수집을 놓치고, 2인에서는 왼쪽 상대 패널을 내 기록으로 읽을 수 있었음
  - [x] 내 패널 아래에만 뜨는 "DJ POWER" 라벨(76×16 템플릿)로 인원 배치와 패널 쪽(`PanelSide`)을 판별, 그 패널 테두리로 재확인
  - [x] `RoiManager`가 결과창 패널 ROI를 판별한 쪽으로 옮겨 읽음 (상단 자켓 제외)
  - [x] GPU 아틀라스: 좌우 고정 탐지 슬롯 4개 + 패널 확인 슬롯 2개 추가(46→52), 캡처가 요청된 쪽의 패널 슬롯을 옮겨 복사, 확인 슬롯으로 1프레임 지연 프레임 배제
  - [x] `verify_pipeline` 샘플 50장 전체 화면·아틀라스 일치 (오른쪽 1인·2인 3장 포함)
  - [x] 실제 게임에서 오픈매치 2인·3인 결과 좌우 모두 인식 확인 (1080p)
- [ ] **13.6 정답 라벨 기반 검증 도구** (방향: 단일 앱 확장보다 디텍션 라이브러리 형태에 집중)
  - [x] 결정 로그에서 일반화할 수 있는 교훈 정리 ([screen-recognition-lessons.md](docs/guides/screen-recognition-lessons.md), A7·E절은 라벨 측정에서 나옴)
  - [x] 라벨 형식(JSONL, 이미지는 SHA-256으로 연결해 저장소에 넣지 않음, `value`/`zero`/`absent`/`illegible`)과 로더 — 재사용 크레이트 `overmax-groundtruth` ([명세](rust/overmax_groundtruth/README.md))
  - [x] 도구: `verify_groundtruth`(판독기 대조, `--draft` 초안), `crop_rois`(스크린샷 ROI 크롭) — 앱 전용 `overmax-tools` / `measure_luma`(회색조 방식별 글자 분리 측정) — `overmax-groundtruth` 예제
  - [x] 라벨 세트: `auto_failures` 354장(현재 판독기 334장 정답, 오답 20장 모두 "읽지 못함"), 선곡 화면 스크린샷 크롭 146장 ([test/groundtruth](test/groundtruth/README.md))
  - [ ] 밝은 일러스트가 비치는 선곡 화면 캡처를 모아 채도 회색조 선택 규칙 재측정 (오픈매치 보라색 `100.00%`/`1000000` 미인식, 교훈 A7·E1). 현재 근거는 1프레임뿐이라 판독기 변경 보류
  - [ ] 결과 화면에서 80% 미만 rate를 범위 밖으로 버리는 동작이 의도인지 확인 (실제 플레이 기록 69.61% 등이 "읽지 못함")
  - [ ] 점수 칸에 `0`만 표시될 때(미플레이) 점수 판독기가 6~7자리만 받아 "읽지 못함"이 되는 동작 확인
  - [ ] `verify_groundtruth`에 프레임 라벨(씬·곡·모드·난이도) 검증 추가
  - [ ] Overmax 밖 저장소에서 `overmax-groundtruth`를 git 의존성으로 써 보기

- [ ] **13.7 단순화 코드 리뷰** — 모듈 14개를 아래쪽부터 하나씩 ([리뷰 문서](docs/plans/2026-12-30-simplify-review.md))
  - [x] 모듈 1: `overmax_cv`, `overmax_frame`, `overmax_core`
  - [x] 모듈 2: `overmax_capture`의 Windows와 공용 코드
  - [ ] 모듈 2에서 남은 확인: 실제 HDR, 10비트 SDR 모니터, 모니터 여러 대, 그래픽 카드 두 개 (Linux 테스트는 CI에서 통과)
  - [x] 모듈 3: `overmax_capture`의 Linux 코드
  - [ ] 모듈 3에서 남은 확인: 실제 Sway·Hyprland·niri·PipeWire (CI의 X11 캡처·창 추적과 portal 테스트는 통과)
  - [x] 모듈 4: `overmax_detect`의 판독기
  - [ ] 모듈 4에서 남은 확인: 실제 결과창에서 점수가 올라가다 멈출 때의 기록 (CI는 통과)
  - [x] 모듈 5: `overmax_detect`의 나머지 (아틀라스, ROI, 씬, 파이프라인)
  - [ ] 모듈 5에서 남은 확인: 1366x768처럼 16:9가 아닌 실제 창, 결과창을 가리는 팝업 (CI는 통과)
  - [x] 모듈 6: `overmax_data`의 설정과 저장
  - [ ] 모듈 6에서 남은 확인: 실제 업로드 뒤 다시 읽지 못했을 때의 Top 50, 인덱스만 지웠을 때 다시 내려받기 (CI는 통과)
  - [x] 모듈 7: `overmax_data`의 외부 통신
  - [ ] 모듈 7에서 남은 확인: 캐시 없이 처음 켰을 때의 실제 화면, 실제 시트의 카테고리 이름, 실제 업로드의 성공 응답, 실제 추천 서버 (CI는 통과)
  - [x] 모듈 8: `overmax_data`의 추천과 기록
  - [ ] 모듈 8에서 남은 확인: 외부 추천의 `EXT` 배지 화면, 실제 추천 서버, 기록이 적은 사람의 실제 권장 레벨
  - [x] 새 곡이 추천 목록을 채우고 늘 같은 6곡인 것: 새 곡끼리 섞고, 사유가 있는 곡에 자리를 내준다
  - [ ] 새 곡 추천에서 남은 확인: 실제 게임에서 곡을 바꿔 가며 보는 목록, 다른 사람의 기록
  - [x] 모듈 9: `overmax_engine` 감지 워커
  - [ ] 모듈 9에서 남은 확인: 실제 게임에서 결과창을 띄운 채 Alt-Tab·최소화, 실제 Linux(X11, Portal)
  - [x] 모듈 10: `overmax_runtime`
  - [ ] 모듈 10에서 남은 확인: 실제 게임에서 결과창의 이전 기록(Alt-Tab), Linux에서의 IPC 서버, 실제 V-Archive 업로드 실패 뒤 다시 하기
  - [x] 모듈 11: `overmax_app`의 `system/`, `bin/`
  - [ ] 모듈 11에서 남은 확인: 실제 Linux에서의 업데이트·재시작과 알림 창, 관리자 권한으로 켠 Overmax가 있을 때, 다음 릴리스에서 실제 GitHub 업데이트
  - [x] 모듈 12: `overmax_app`의 `ui/platform/`
  - [ ] 모듈 12에서 남은 확인: 실제 게임에서 클릭·드래그·포커스, 고배율 모니터와 모니터 여러 대, 탐색기 재시작, 실제 Linux에서 화면 다시 만들기와 알림 창
  - [x] 모듈 13: `overmax_app`의 나머지 `ui/`
  - [ ] 모듈 13에서 남은 확인: 실제 게임 위의 화면, 업로드 기록 창이 닫히는 시간, 저장 실패 문구, 저장 뒤 바뀌는 추천과 IPC, 실제 Linux의 패널과 앱 메뉴
  - [x] 모듈 14: `overmax_groundtruth`, `overmax_tools`
  - [ ] 모듈 14에서 남은 확인: 실제 디버그 창의 자켓 유사도, Linux에서 도구 돌리기
  - [x] 1600x900 선곡 화면의 점수 오독: 점수 템플릿을 같은 글자 높이로 새로 떴다 (크기를 바꾼 화면 357번 중 67번 → 0번)
  - [x] 작은 화면의 rate 오독: rate 템플릿도 같은 방법으로 새로 떴다 (2,975번 중 230번 → 3번)
  - [ ] 작은 창에서 남은 확인: 실제 1280x720·1600x900 게임 창의 선곡 화면, 오픈매치 결과창, 점수·rate (지금까지는 큰 스크린샷을 줄여서 확인. GDI·Linux)
  - [x] 1080p보다 작은 창에서 오픈매치 결과창을 알아보지 못함: 라벨을 소수점 자리까지 맞춰 읽고, 모드는 테두리 안쪽에서 읽는다 (GDI·Linux)
  - [ ] 작은 창의 오픈매치 결과창에서 난이도 글자를 읽지 못할 때가 있음: 1600x900에서 33장 중 13장 (틀리게 읽지는 않는다). **다음에 여기부터**: 아래 프리스타일 결과창과 원인이 같은지 먼저 확인한다
  - [x] 작은 창에서 선곡 화면을 놓치고 곡을 틀림: 카테고리 띠는 띠 안쪽 열만 읽고, 자켓은 소수점 자리까지 맞춰 1080p 크기로 읽는다 (GDI·Linux)
  - [ ] 흰 카테고리 띠는 작은 창에서 아직 놓칠 때가 있음: 84장 중 1280x720에서 2장, 1366x768에서 2장 (곡 246, 254. 띠의 색 균등성 기준에 걸린다)
  - [ ] 작은 창의 프리스타일 결과창을 읽지 못할 때가 있음: 27장 중 720에서 1장, 768에서 3장, 900과 990에서 2장씩, 같은 파일은 한 번만 셈 (틀리게 읽지는 않는다. 원인은 아직 보지 않았다)
  - [x] 즐겨찾기에 등록한 어두운 자켓의 곡을 알아보지 못함 (이슈 62): 해시 마스크의 방향을 바로잡고, 표시를 주변색으로 메운 뒤 찾는다
  - [ ] 즐겨찾기 표시에서 남은 확인: 실제 게임에서 즐겨찾기한 어두운 자켓의 곡들, HDR 화면 (노란색 기준은 SDR 스크린샷에서 정했다)
