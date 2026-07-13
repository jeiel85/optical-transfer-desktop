# 18. 구현 체크리스트

이 문서는 `08_IMPLEMENTATION_GOALS.md`를 실제 티켓 단위로 실행하기 위한 한국어 체크리스트입니다. 체크박스를 완료하더라도 해당 GOAL의 Exit gate를 통과하기 전에는 완료로 간주하지 않습니다.

## 공통 완료 조건

모든 작업은 다음 조건을 만족해야 합니다.

- [ ] 변경 범위가 한 가지 책임으로 제한되어 있다.
- [ ] 공개 API와 에러 유형이 문서화되어 있다.
- [ ] 비정상 입력·취소·종료 경로가 테스트되었다.
- [ ] 새 큐·버퍼·파일·메모리 할당에 상한이 있다.
- [ ] 로그에 파일 내용·키·전체 경로·QR 원문이 포함되지 않는다.
- [ ] 새 의존성의 라이선스와 출처가 확인되었다.
- [ ] 실제 실행한 검증 명령과 결과가 PR에 기록되었다.
- [ ] 하드웨어에서만 검증 가능한 부분은 미검증 상태를 명시했다.

---

## GOAL 0 — 저장소와 결정적 빌드

### G0-01 저장소 초기화

- [ ] `starter/`를 새 저장소 루트로 복사한다.
- [ ] 설계 묶음의 `docs/`, `schemas/`, `test-vectors/`를 함께 복사한다.
- [ ] 프로젝트 라이선스를 결정하고 실제 LICENSE 파일을 추가한다.
- [ ] 기본 브랜치 보호와 PR 규칙을 설정한다.

### G0-02 도구 버전 검증

- [ ] Rust 공식 릴리스에서 지정 버전을 재확인한다.
- [ ] Node.js LTS와 pnpm 메이저 버전을 재확인한다.
- [ ] Tauri 2 공식 생성 도구를 사용한다.
- [ ] `Cargo.lock`, `pnpm-lock.yaml`을 커밋한다.

### G0-03 워크스페이스

- [ ] 모든 코어 crate와 도구가 빈 상태로 컴파일된다.
- [ ] crate 간 의존 방향을 `02_SYSTEM_ARCHITECTURE.md`와 일치시킨다.
- [ ] 순환 의존성이 없다.
- [ ] 프로젝트 crate는 기본적으로 `unsafe`를 금지한다.

### G0-04 UI 셸

- [ ] Tauri 2 + React + TypeScript 앱이 열린다.
- [ ] 빌드 버전·커밋·프로토콜 버전을 표시한다.
- [ ] TypeScript strict 옵션을 활성화한다.
- [ ] CSP와 Tauri capability를 최소 권한으로 설정한다.
- [ ] HTTP, shell, generic filesystem API를 노출하지 않는다.

### G0-05 CI와 공급망

- [ ] fmt, clippy, test, lint, typecheck가 CI에서 실행된다.
- [ ] `cargo deny`의 license/source/advisory 규칙이 실행된다.
- [ ] 프런트엔드 의존성 감사 명령을 설정한다.
- [ ] Git dependency와 wildcard version을 금지한다.

**GOAL 0 종료:** `08_IMPLEMENTATION_GOALS.md`의 모든 명령이 Windows 개발 PC와 CI에서 통과한다.

---

## GOAL 1 — OTX/1 프레임과 가상 채널

### G1-01 고정 헤더

- [ ] 48바이트 헤더를 필드별 big-endian으로 직렬화한다.
- [ ] 구조체 메모리 transmute를 사용하지 않는다.
- [ ] header CRC와 frame CRC를 독립적으로 검사한다.
- [ ] 4096바이트 하드 상한과 협상 상한을 모두 검사한다.
- [ ] 모든 길이 계산에 checked arithmetic을 사용한다.

### G1-02 파서

- [ ] 잘린 헤더, 잘못된 magic/version/header_len/reserved를 구분한다.
- [ ] 알 수 없는 필수 frame type을 거부한다.
- [ ] OPTIONAL frame 처리 규칙을 구현한다.
- [ ] 임의 바이트에서 panic하지 않는다.

### G1-03 결정적 payload

- [ ] HELLO CBOR를 결정적 인코딩하고 `schemas/otx1.cddl` 및 숫자 레지스트리와 일치시킨다.
- [ ] UTF-8·배열 수·map 수·payload 크기에 상한을 둔다.
- [ ] 알 수 없는 키와 중복 키 정책을 테스트한다.

### G1-04 테스트 벡터

- [ ] `frame-vector-001-hello.json`과 byte-for-byte 일치한다.
- [ ] KEEPALIVE·DATA·ACK 벡터의 구조/CRC를 Goal 1에서 파싱하고, 암호화 필드 검증은 Goal 4에서 활성화한다.
- [ ] CRC를 중간값까지 비교한다.
- [ ] 벡터 생성 스크립트와 Rust 결과가 독립적으로 일치한다.

### G1-05 가상 광학 채널

- [ ] drop, duplicate, corrupt, reorder, delay를 개별·조합 설정한다.
- [ ] random seed를 고정해 실패를 재현한다.
- [ ] fake clock으로 timeout을 실제 대기 없이 검증한다.
- [ ] 큐 크기와 reorder window 상한을 강제한다.

### G1-06 도구

- [ ] `otx-cli frame encode`를 구현한다.
- [ ] `otx-cli frame decode`를 구현한다.
- [ ] `otx-cli channel simulate`를 구현한다.
- [ ] 사람이 읽을 수 있는 출력과 JSON 출력을 분리한다.

---

## GOAL 2 — 표준 QR과 단방향 카메라 링크

### G2-01 ZXing 어댑터

- [ ] ZXing-C++ 공식 Rust 래퍼의 정확한 버전·feature를 고정한다.
- [ ] QR 외 포맷 탐색을 비활성화하여 비용을 제한한다.
- [ ] quiet zone, 오류정정, module size를 프로필로 만든다.
- [ ] 최대 총 OTX 프레임 크기와 QR 프로필별 payload 상한 self-test를 앱 시작 또는 진단 도구에서 수행한다.

### G2-02 카메라 어댑터

- [ ] 카메라 열거·열기·닫기를 `CameraBackend` 뒤에 구현한다.
- [ ] 장치 ID는 재부팅·재연결 안정성을 조사하고 결과를 문서화한다.
- [ ] format 목록과 실제 열린 format의 차이를 기록한다.
- [ ] busy, permission denied, unplug를 개별 오류로 구분한다.

### G2-03 캡처 파이프라인

- [ ] 캡처 스레드는 디코더를 기다리지 않는다.
- [ ] 큐가 가득 차면 오래된 프레임을 버린다.
- [ ] ROI가 없을 때 전체 탐색, 추적 중에는 ROI 탐색을 수행한다.
- [ ] 실패 횟수에 따라 ROI를 확장하고 전체 탐색으로 복귀한다.
- [ ] RGB 전체 변환을 피하고 가능한 luminance plane을 사용한다.

### G2-04 표시 파이프라인

- [ ] QR module이 정수 픽셀 배율로 렌더링된다.
- [ ] CSS 보간·antialiasing으로 경계가 흐려지지 않는다.
- [ ] 100/125/150/200% DPI에서 실제 픽셀을 확인한다.
- [ ] 화면 전환과 카메라 프레임 타이밍을 계측한다.

### G2-05 하드웨어 검증

- [ ] 10,000개 카운터 중 unique/duplicate/gap을 기록한다.
- [ ] 30분 동안 메모리·큐·CPU가 안정적이다.
- [ ] 10초 가림 후 자동 복구한다.
- [ ] 결과는 장치 모델·해상도·FPS·거리·각도와 함께 저장한다.

---

## GOAL 3 — 양방향 링크와 역할 결정

- [ ] 두 장치가 동시에 HELLO를 표시한다.
- [ ] 역할 tuple 비교가 양쪽에서 같은 A/B를 만든다.
- [ ] session ID가 테스트 벡터와 일치한다.
- [ ] HELLO/HELLO_ACK 재전송과 중복 처리가 멱등적이다.
- [ ] control sequence와 replay window를 구현한다.
- [ ] ACK, KEEPALIVE, FLOW를 bulk보다 우선한다.
- [ ] reverse RTT와 decode 품질을 계산한다.
- [ ] profile 하향은 빠르게, 상향은 안정 구간 후에만 수행한다.
- [ ] activation sequence 전까지 양쪽이 같은 기존 프로필을 유지한다.
- [ ] 1시간 양방향 PING 테스트를 수행한다.

---

## GOAL 4 — 안전한 세션

- [ ] OS CSPRNG로 endpoint nonce·ephemeral key를 만든다.
- [ ] X25519 all-zero shared secret을 거부한다.
- [ ] HELLO 순서와 협상값을 transcript에 결합한다.
- [ ] HKDF 출력을 방향별 키·nonce prefix·confirm/resume key로 정확히 분할한다.
- [ ] 6자리 SAS가 양쪽에서 동일하다.
- [ ] 사용자 확인 전에는 파일 제안을 허용하지 않는다.
- [ ] KEY_CONFIRM부터 모든 frame을 AEAD로 인증한다.
- [ ] header 48바이트 전체를 AAD로 사용한다.
- [ ] nonce를 caller가 임의 지정하지 못하게 한다.
- [ ] 인증 성공 후에만 replay window를 갱신한다.
- [ ] frame/handshake 벡터와 one-bit mutation 테스트를 통과한다.
- [ ] 로그와 support bundle에 비밀값이 없는지 자동 검사한다.

---

## GOAL 5 — 단일 파일 스트리밍 전송

### 송신

- [ ] 파일을 순차/블록 단위로 읽는다.
- [ ] 원본 SHA-256을 스트리밍 계산한다.
- [ ] 안전한 파일명·크기·digest manifest를 만든다.
- [ ] direct symbol을 bounded window로 스케줄링한다.
- [ ] ACK bitmap/상태를 반영해 필요한 symbol만 재전송한다.

### 수신

- [ ] 제안 수락 전에는 파일 내용을 쓰지 않는다.
- [ ] 목적지 공간·충돌 정책을 확인한다.
- [ ] 전용 partial 파일에만 쓴다.
- [ ] block의 범위와 중복 write를 검증한다.
- [ ] transformed/original digest를 모두 검증한다.
- [ ] 검증 후에만 atomic commit한다.

### 실패 처리

- [ ] disk full, read failure, write failure, source 변경을 테스트한다.
- [ ] cancel은 멱등적이다.
- [ ] final 파일이 실패 전에 노출되지 않는다.
- [ ] path traversal/absolute path/reserved Windows name을 거부한다.

---

## GOAL 6 — 압축·RaptorQ·배치·동시 양방향

- [ ] 최대 4MiB 분산 샘플로 압축 이득을 예측한다.
- [ ] 예상 절감이 5% 미만이면 압축하지 않는다.
- [ ] zstd를 스트리밍으로 실행한다.
- [ ] 변환 스트림 digest를 별도로 계산한다.
- [ ] block size와 symbol size를 협상값으로 사용한다.
- [ ] systematic symbol을 먼저 전송한다.
- [ ] ACK 품질에 따라 repair symbol 수를 조절한다.
- [ ] 인증 실패 symbol은 FEC에 전달하지 않는다.
- [ ] 활성 decoder 수와 메모리 예산을 제한한다.
- [ ] 다중 파일 일부 수락/거절을 지원한다.
- [ ] A→B와 B→A bulk가 starvation 없이 공정하게 진행된다.

---

## GOAL 7 — 종료 후 재개

- [x] journal format version과 migration 정책을 구현한다. (`JOURNAL_FORMAT_VERSION`, `TransferJournalV1::from_cbor`가 알 수 없는 버전을 `UnsupportedJournalVersion`으로 거부)
- [x] journal에는 세션 트래픽 키·ephemeral private key·raw resume capability·평문 파일 내용이 없다. (`resume_capability_hash` + opaque `resume_secret_ref`만 저장; 원문 capability는 `ResumeSecretStore`를 통해서만 존재)
- [x] verified block만 checkpoint한다. (`verified_blocks: Vec<u32>`는 호출자가 명시적으로 검증한 블록만 전달)
- [x] temp write → flush → atomic replace 순서를 사용한다. (`write_journal_atomic`; crash-before/after-rename 테스트로 검증)
- [x] 재시작 후 stale partial을 탐색하되 자동 삭제 범위를 제한한다. (`discover_stale_transfers`/`cleanup_stale_transfer`; 소유 파일만 정확히 삭제, containment 검사, 무관 파일 보존 테스트)
- [x] 새 X25519 세션에서 resume offer를 수행한다. (통합 테스트가 완전히 새로운 `establish_session_pair`로 재핸드셰이크 후 RESUME_OFFER 수행)
- [x] 원래 세션에서 stream별 resume capability를 파생한다. (`derive_resume_capability`가 원 세션의 `resume_binding_key` 사용)
- [x] 송신측 capability는 Windows DPAPI 기반 `ResumeSecretStore`에 저장하고 journal에는 opaque reference와 hash만 둔다. (`WindowsDpapiSecretStore`; 실제 DPAPI 라운드트립 테스트 통과)
- [x] 새 SAS-confirmed session에서 capability hash·manifest hash·파일 fingerprint를 비교한다. (`reconcile_offer_entry`가 세 항목 모두 constant-time/직접 비교)
- [x] source/partial 변경 시 안전하게 거부하거나 처음부터 시작한다. (source/partial 변조 시 `RestartZero` 결정, 통합 테스트로 검증)
- [x] 각 atomic 지점 강제 종료 테스트를 수행한다. (journal 교체 지점의 crash-before/after-rename 테스트; DPAPI secret 파일 쓰기는 단일 쓰기로 원자적 교체가 아니며 중단 시 다음 읽기에서 안전하게 실패함 — 상세는 완료 보고 참고)

---

## GOAL 8 — 제품 UI와 하드웨어 하드닝

- [ ] 첫 실행, 카메라 선택, 정렬, SAS, 제안, 전송, 완료, 오류 화면을 구현한다.
- [ ] 사용자가 현재 송신·수신·검증 상태를 구분할 수 있다.
- [ ] 표시 진행률은 sender display가 아니라 receiver verified bytes를 기준으로 한다.
- [ ] 한국어와 영어 문자열 리소스를 제공한다.
- [ ] 키보드만으로 주요 흐름을 수행할 수 있다.
- [ ] 색상 외 아이콘·문구로 상태를 전달한다.
- [ ] privacy shutter·camera busy·permission denied를 행동 가능한 문구로 안내한다.
- [ ] 화면 절전 방지는 세션 동안만 적용하고 종료 시 복구한다.
- [ ] support bundle은 내보내기 전 포함 항목을 보여준다.
- [ ] 인증 장비 조합별 테스트 기록을 남긴다.

---

## GOAL 9 — 릴리스

- [ ] Release 빌드에 debug secret/log 기능이 없다.
- [ ] 설치·복구 설치·제거·재설치가 깨끗한 VM에서 통과한다.
- [ ] 코드 서명과 서명 검증 절차가 문서화되어 있다.
- [ ] SBOM과 THIRD_PARTY_NOTICES를 생성하고 검토한다.
- [ ] 방화벽/패킷 캡처로 기본 실행 중 네트워크 통신이 없음을 확인한다.
- [ ] parser fuzz, virtual loss soak, optical hardware soak를 수행한다.
- [ ] 지원 범위·보안 한계·물리적 관찰 가능성을 명시한다.
- [ ] 릴리스 체크섬과 rollback 절차를 제공한다.

---

## GOAL 10 — 선택적 고속 코덱

- [ ] 표준 QR 모드를 변경하지 않는 별도 adapter로 구현한다.
- [ ] MPL-2.0 의무와 수정 파일 공개 범위를 검토한다.
- [ ] OTX frame·AEAD envelope를 가능한 그대로 유지한다.
- [ ] codec capability와 calibration을 별도 협상한다.
- [ ] 동일 장비에서 표준 QR 대비 유의미한 실측 개선을 증명한다.
- [ ] native parser fuzz와 패키징 검증을 별도로 통과한다.
