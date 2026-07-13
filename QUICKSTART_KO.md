# 구현 시작 안내서

이 묶음은 두 노트북의 **화면을 송신기**, **웹캠을 수신기**로 사용하여 QR 프레임으로 파일을 주고받는 데스크톱 앱의 구현 설계서입니다.

## 최종 결정

- 기존 프로젝트를 포크하지 않고 새 저장소에서 구현합니다.
- 앱 코어는 Rust, UI는 Tauri 2 + React + TypeScript를 사용합니다.
- 첫 플랫폼은 Windows 11 x64입니다.
- 표준 QR 엔진은 ZXing-C++의 공식 Rust 래퍼를 사용합니다.
- 카메라는 교체 가능한 추상화 뒤에 두고, 첫 백엔드 후보로 Nokhwa를 사용합니다.
- 누락 프레임 복구는 RaptorQ 어댑터를 사용합니다.
- 보안 세션은 X25519, HKDF-SHA256, ChaCha20-Poly1305, 6자리 SAS 상호 확인으로 구성합니다.
- 파일은 메모리에 통째로 올리지 않고 블록 단위로 읽고 씁니다.
- 네트워크, 계정, 서버, 광고, 분석 SDK는 기본 제품에 넣지 않습니다.

## 반드시 읽을 순서

1. `README.md`
2. `docs/00_EXECUTIVE_SUMMARY.md`
3. `docs/01_PRODUCT_REQUIREMENTS.md`
4. `docs/02_SYSTEM_ARCHITECTURE.md`
5. `docs/03_PROTOCOL_SPECIFICATION.md`
6. `docs/19_PAYLOAD_SCHEMAS.md`와 `schemas/otx1.cddl`
7. `docs/05_SECURITY_THREAT_MODEL.md`
8. `docs/08_IMPLEMENTATION_GOALS.md`
9. 현재 구현할 GOAL과 관련된 세부 문서
10. `docs/16_AI_CODING_PLAYBOOK.md`

## 가장 먼저 할 일

`starter/`를 새 Git 저장소의 루트로 복사한 다음 Goal 0부터 진행합니다. 실제 버전은 Goal 0에서 공식 소스를 다시 확인하고 lockfile로 고정합니다.

```powershell
Copy-Item -Recurse .\starter\* D:\Project\optical-transfer-desktop\
Set-Location D:\Project\optical-transfer-desktop
git init
cargo check --workspace
```

starter는 **컴파일 완성본이 아니라 아키텍처 경계와 초기 파일을 제공하는 부트스트랩**입니다. Tauri 앱 생성 결과와 정확한 dependency feature는 Goal 0에서 현재 공식 템플릿에 맞춰 고정해야 합니다.

## 코딩 순서

| GOAL | 구현 결과 |
|---:|---|
| 0 | 저장소, 빌드, CI, 빈 앱 |
| 1 | OTX/1 패킷과 가상 손실 채널 |
| 2 | QR 생성·카메라 디코딩·단방향 카운터 |
| 3 | 양방향 HELLO/ACK와 링크 적응 |
| 4 | 암호화 페어링과 6자리 확인 코드 |
| 5 | 단일 파일 스트리밍 전송 |
| 6 | 압축·RaptorQ·다중 파일·양방향 공정성 |
| 7 | 종료 후 재개와 저널 복구 |
| 8 | 제품 UI와 하드웨어 호환성 |
| 9 | 설치·서명·보안·릴리스 검증 |

각 GOAL은 `docs/08_IMPLEMENTATION_GOALS.md`의 Exit gate가 통과하기 전에는 완료 처리하지 않습니다.

## 첫 번째 Claude Code 요청문

```text
현재 저장소는 Optical Transfer Desktop 설계 묶음의 starter로 생성되었다.
먼저 README.md, QUICKSTART_KO.md, docs/00_EXECUTIVE_SUMMARY.md,
docs/02_SYSTEM_ARCHITECTURE.md, docs/08_IMPLEMENTATION_GOALS.md의 Goal 0,
docs/10_BUILD_RELEASE_OPERATIONS.md, docs/11_DEPENDENCY_LICENSE_MATRIX.md,
docs/14_CODING_STANDARDS.md, docs/16_AI_CODING_PLAYBOOK.md를 읽어라.

Goal 0만 구현하라. 현재 공식 소스에서 버전을 다시 검증하고 Rust/Tauri/Node/pnpm을 고정하라.
워크스페이스와 빈 크레이트, Tauri 2 + React UI, CI, cargo-deny, lint/test 명령을 구성하라.
카메라, QR, 암호화, 파일 전송 기능은 아직 구현하지 마라.
작업 전 파일 단위 계획을 제시하고, 작업 후 실제 실행한 검증 명령과 결과를 보고하라.
```

## 주의사항

- 영상에서 보인 동작을 똑같이 흉내 내는 것이 첫 목표가 아닙니다. 먼저 가상 채널에서 패킷과 상태 머신을 검증합니다.
- CRC32는 오류 검출용이며 암호학적 인증이 아닙니다.
- 카메라 프레임을 Tauri JSON 이벤트로 보내지 않습니다.
- QR 속도는 하드웨어 측정값으로 결정하며 설계서의 목표치를 보장값으로 취급하지 않습니다.
- `libcimbar` 고속 모드는 표준 QR 제품이 완성된 뒤 별도 어댑터로 검토합니다.
