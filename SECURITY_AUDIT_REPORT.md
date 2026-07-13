# OTX/1 Protocol & Optical Transfer Desktop Security Audit Report

**문서 기준일**: 2026-07-13  
**감사 대상**: Optical Transfer Desktop (OTD) 설계 사양서 및 OTX/1 프로토콜 규격서  
**평가 등급**: **보완 필요 (Needs Hardening)**

---

## 1. 개요 (Executive Summary)

본 보고서는 **Optical Transfer Desktop (OTD)** 및 **OTX/1 프로토콜**(baseline: 2026-07-13) 설계서 상의 암호학적 구현, 상태 제어, 에어갭 통신 모델을 체계적으로 검토하여 잠재적인 보안 결함 및 논리적 오작동 위험을 평가한 결과입니다.

검토 결과, 본 프로젝트는 에어갭 환경 내에서의 무선 통신 대안으로서 **X25519 Ephemeral DH**, **ChaCha20-Poly1305 AEAD**, 그리고 **6자리 SAS(Short Authentication String)** 대조 방식을 결합하여 패시브 도청 및 단순 패킷 주입을 차단하는 모범적인 기본 구조를 설계하였습니다.

그러나 공격자가 물리적 광학 채널을 조작할 수 있는 MITM(중간자) 환경을 가정할 때, **실시간 SAS 코드 충돌 우회 공격(Precomputation Attack)**을 비롯하여 **메모리 고갈 DoS**, **Pre-SAS 단계의 프로토콜 다운그레이드 공격** 등 치명적인 구조적 결함들이 식별되었습니다. 아래의 세부 분석 및 권고사항을 검토하여 구현 전(Goal 0) 프로토콜 스펙 및 구조 설계에 반영할 것을 권장합니다.

---

## 2. 신뢰 경계 및 위협 데이터 흐름도

```mermaid
flowchart TD
    subgraph "Local PC (Trusted Domain)"
        SRC[Source File] --> RustCore[Trusted Rust Core]
        DPAPI[Windows DPAPI] <--> RustCore
        TauriIPC[Restricted Tauri IPC] <--> RustCore
        UI[React WebView UI] <--> TauriIPC
    end

    subgraph "Optical Channel (Untrusted Medium)"
        RustCore -->|Display QR| Disp[Screen]
        Disp -.->|Passive Record / MITM Relay| MITM[Attacker / MITM]
        MITM -.->|Crafted QR Input| Cam[Camera]
    end

    subgraph "Parser & Decoder (Risk Boundary)"
        Cam --> NativeDec[ZXing Native Decoder]
        NativeDec --> Pars[Strict protocol parser]
        Pars --> RustCore
    end
```

---

## 3. 핵심 설계 결함 및 취약점 분석 (Key Findings)

### V-01: Ephemeral DH 키 교환 시 오프라인 SAS 충돌 탐색(Precomputation MITM) 취약점
* **위험도**: **High**
* **발견 지점**: `docs/03_PROTOCOL_SPECIFICATION.md` 7.5절 / `docs/05_SECURITY_THREAT_MODEL.md` 3절 (A3)
* **내용**: 
  - `sas_value`는 6자리 10진수 숫자($000000 \sim 999999$)로 총 100만 가지의 가능성을 가집니다.
  - OTX/1의 HELLO 전송 단계에서 각 기기는 자신의 `ephemeral_public_key`와 `endpoint_nonce`를 평문으로 노출시킵니다.
  - 공격자가 중간자(MITM)로 개입할 경우, 장치 A의 HELLO(공개키 $PK_A$, 논스 $N_A$)를 감청한 뒤, 자신의 가짜 공개키 $PK'_E$와 논스 $N'_E$를 조작하여 장치 B로 전달할 수 있습니다.
  - 이때 공격자는 장치 A와 장치 B 양쪽 세션에서 계산될 각각의 $sas\_value_A$와 $sas\_value_B$가 서로 동일해지도록 하는 $PK'_E$와 $N'_E$의 조합을 **오프라인에서 무차별 대입(Brute-force)으로 탐색**할 수 있습니다. 100만 번의 해시 및 X25519 연산은 현대 CPU/GPU로 수 밀리초에서 수 초 내에 완료되므로, 실시간 통신 중에도 "SAS 충돌 쌍"을 매우 쉽게 생성하여 MITM 공격을 은폐할 수 있습니다.
* **영향**: 사용자는 화면에 표시된 6자리 SAS 코드가 일치하는 것을 보고 신뢰할 수 있는 세션으로 오인하여 승인하게 되며, 공격자는 양쪽 기기의 통신을 완전히 해독 및 위조할 수 있습니다.
* **대안**: 
  - **Commit-Reveal Scheme 도입**: HELLO 단계에서 임시 공개키를 직접 교환하는 대신, 공개키와 논스의 해시값(Commitment)을 먼저 교환하게 합니다. 양쪽 장치가 상대방의 Commitment를 모두 정상 수신한 것이 확인된 이후에만 실제 공개키와 논스(Reveal)를 노출하도록 프로토콜을 변경해야 합니다. 이를 통해 공격자가 상대의 공개키를 확인한 뒤 자신의 공개키를 SAS에 맞추어 역산하는 행위가 완전히 차단됩니다.

---

### V-02: 에어갭 환경에서의 무상태(Stateless) 연결 요청에 따른 Rate Limiting 구현 한계
* **위험도**: **High**
* **발견 지점**: `docs/05_SECURITY_THREAT_MODEL.md` 3절 (A3)
* **내용**:
  - 위협 모델은 "repeated failed pairing attempts must be rate-limited"를 가이드합니다.
  - 그러나 OTD는 순수 오프라인 로컬 환경에서 작동하며, HELLO 프레임은 암호화되지 않은 상태로 브로드캐스트됩니다.
  - 공격자는 연결 시도 시마다 `implementation_instance_nonce`, `endpoint_nonce`, 혹은 `session_id`를 임의로 변경하여 전송할 수 있으며, 수신기는 이를 기존 공격자와 무관한 완전히 새로운 장치의 정상적인 요청으로 간주합니다.
* **영향**: 무작위 연결 요청 폭주(Connection Flooding)를 통해 수신 측 장치를 마비시키거나, 사용자가 피로감(SAS fatigue) 또는 오작동으로 인해 악성 세션을 잘못 승인하도록 유도할 수 있습니다.
* **대안**:
  - 프로토콜 상의 차단 정책에 의존하지 않고, UI/UX 흐름 상에서 사용자가 물리적으로 **"새 기기 연결 요청 승인"** 버튼을 명시적으로 클릭해야만 다음 단계(`Provisional`)로 진입할 수 있는 수동 게이트웨이 설계를 강화해야 합니다.
  - 10초 내 수신된 서로 다른 HELLO 요청이 3회 이상일 경우 시스템을 강제로 `Advertising` 상태에서 일시 정지(`Backoff`) 시키는 로직을 추가합니다.

---

### V-03: DATA / REPAIR 프레임 파라미터 미검증에 따른 메모리 고갈(DoS) 및 OOM 취약점
* **위험도**: **Medium**
* **발견 지점**: `docs/03_PROTOCOL_SPECIFICATION.md` 11절 (`DATA` and `REPAIR` payloads)
* **내용**:
  - 개별 DATA/REPAIR 프레임에는 `block index`, `encoding symbol ID`, `symbol length`, `source block logical length`가 포함되어 있습니다.
  - 수신 스레드는 비디오 입력 스트림으로부터 바이트를 받아 실시간으로 버퍼를 할당하고 디코딩을 시도합니다.
  - 만약 악의적인 송신자(혹은 공격자)가 최초 세션 수립 시 보낸 `MANIFEST`와 무관하게, 특정 DATA 프레임 내에 매우 큰 `symbol length`나 조작된 `source block logical length`를 실어 보낼 경우, 수신 장치가 이에 상응하는 크기의 메모리를 동적 할당(Dynamic Allocation)하여 시스템 자원을 고갈시킬 수 있습니다.
* **영향**: 수신기 프로세스가 OOM(Out of Memory)으로 인해 비정상적으로 크래시되거나, 로컬 메모리 손상 취약점으로 이어질 수 있습니다.
* **대안**:
  - 세션 수립 단계에서 합의된 `MANIFEST`의 `block_size`와 `symbol_size`를 상한 장벽(Hard Constraint)으로 캐싱해야 합니다.
  - 개별 프레임 수신 시 헤더의 `symbol length`와 `source block logical length`가 캐싱된 값 이하인지, 그리고 `MANIFEST`에 명시된 블록 범위 내에 속하는지 파서 수준에서 엄격한 **상호 검증(Strict Cross-Validation)**을 수행한 뒤 메모리를 할당해야 합니다.

---

### V-04: HELLO 단계의 평문 전송에 따른 Pre-SAS 단계 프로토콜 다운그레이드 공격
* **위험도**: **Medium**
* **발견 지점**: `docs/03_PROTOCOL_SPECIFICATION.md` 18절 (Versioning)
* **내용**:
  - OTX/1 프로토콜은 평문 HELLO 정보를 교환하여 최고 버전 및 지원 코덱을 협상합니다.
  - 비록 협상 결과가 `transcript_hash`에 바인딩되어 최종 SAS 단계에서 검증되지만, 사용자 승인이 나기 "전" 상태에서 공격자는 중간자 개입을 통해 강제로 구버전 프로토콜(예: 사후에 발견된 취약점이 있는 레거시 파서 경로)을 선택하게 만들 수 있습니다.
* **영향**: 보안 강도가 취약해지거나, 구버전 파서의 메모리 버그(예: Buffer Overflow)를 유발하는 악성 페이로드를 전달하여 사용자가 SAS 코드를 대조하기도 전에 기기를 감염시킬 위험이 있습니다.
* **대안**:
  - 구현체는 컴파일러 단계 혹은 런타임 설정에서 **최소 보안 프로토콜 버전(Min Safe Version)**을 엄격하게 제한해야 합니다.
  - 평문 파서(HELLO 디코더)는 보안 경계의 최전선에 위치하므로, 해당 파서에 대해 가혹한 조건의 Fuzzing 테스트 체계를 최우선으로 구축해야 합니다.

---

### V-05: 세션 수립 단계별 독립적 타임아웃의 부재 (자원 독점 DoS)
* **위험도**: **Low**
* **발견 지점**: `docs/03_PROTOCOL_SPECIFICATION.md` 15절 / `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` 1절
* **내용**:
  - 전체 세션 타임아웃 및 보유 한도는 120초로 상당히 길게 설정되어 있습니다.
  - OTD는 기본적으로 1:1 페어링 연결 구조를 갖습니다.
  - 만약 연결 요청 장치가 `AwaitingUserConfirm` 또는 `Confirming` 단계에서 사용자의 수락 입력을 대기한다는 핑계로 아무 작업도 하지 않거나, 주기적인 KEEPALIVE(2초 간격)만 던지며 세션을 유지하는 경우(Slowloris 스타일의 공격), 수신 장치는 120초 동안 해당 불완전 세션을 점유하고 있게 됩니다.
* **영향**: 정상적인 다른 기기와의 페어링 시도가 차단되어 영구적인 서비스 거부(DoS) 상태를 유발할 수 있습니다.
* **대안**:
  - 세션 전체 타임아웃 외에, 세션 상태 기기 전이별 **세부 서브 타임아웃(Sub-timeout)**을 부여해야 합니다.
  - 예: `Advertising` -> `Provisional` 진입 후 15초 내에 사용자의 승인이 완료되지 않으면 세션을 강제 파기(Close)하고 Idle 상태로 회귀하도록 설계합니다.

---

### V-06: Windows DPAPI 기반 Resume Credential 관리 시 동일 사용자 계정 내 타 프로세스로부터의 노출 위험
* **위험도**: **Low**
* **발견 지점**: `docs/05_SECURITY_THREAT_MODEL.md` 9.1절 / `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` 11절
* **내용**:
  - 이어받기(Resume) 세션을 위해 저장되는 `resume_capability`는 Windows의 DPAPI를 통해 암호화되어 로컬에 저장됩니다.
  - DPAPI(기본 설정)는 동일한 Windows 사용자 세션에서 작동하는 모든 프로세스(예: 백그라운드 악성 맬웨어, 웹 브라우저의 악성 플러그인 등)에 대해 자유로운 복호화를 허용합니다.
* **영향**: 기기 내에 상주하는 다른 무권한/저권한 악성 소프트웨어가 저장소에서 `resume_capability`를 손쉽게 디코딩하여, 추후 에어갭 세션이 재수립될 때 전송 흐름에 개입하거나 이전 전송 저널 정보를 매핑해 악용할 소지가 있습니다.
* **대안**:
  - DPAPI 보호를 수행할 때 `CryptProtectData`의 `pOptionalEntropy` 매개변수에 **애플리케이션 특정 키 정보** 또는 **런타임 시점에 사용자 마스터 패스워드 등으로부터 파생된 추가 솔트**를 주입하여, 동일 사용자 세션에 있더라도 타 프로세스가 키 없이 쉽게 복호화할 수 없도록 강도를 높여야 합니다.

---

## 4. 보안 감사 대응 액션 아이템 요약

| ID | 취약점 요약 | 위험도 | 액션 아이템 (개선 방안) |
|:---:|---|:---:|---|
| **V-01** | Ephemeral DH 교환 시 오프라인 SAS 충돌 탐색 (MITM) | **High** | **Commit-Reveal Scheme**을 프로토콜에 구현하여 공개키 선노출을 방지. |
| **V-02** | 무상태 연결 요청에 따른 Rate Limiting 한계 | **High** | 연결 요청 진입 단계에 **수동 사용자 승인 게이트** 설계 및 Backoff 도입. |
| **V-03** | DATA/REPAIR 매개변수 조작을 통한 DoS 및 OOM | **Medium** | `MANIFEST` 기반의 Hard Constraint와 **엄격한 상호 검증** 로직 추가. |
| **V-04** | HELLO 단계 평문 전송에 따른 다운그레이드 공격 | **Medium** | 최저 안전 버전 강제 제한 및 평문 파서 대상 **Fuzzing 검증** 필수화. |
| **V-05** | 세션 수립 단계별 타임아웃 부재로 인한 DoS | **Low** | 세션 상태별 독립적 **서브 타임아웃(예: 15초)** 스펙 추가. |
| **V-06** | Windows DPAPI의 동일 사용자 세션 내 복호화 허용 | **Low** | DPAPI 사용 시 **`optionalEntropy` 매개변수 적용**으로 암호 강도 보강. |

---

## 5. 결론 및 승인 제언

현재의 **OTX/1 프로토콜** 설계는 전반적으로 에어갭 전송이라는 특수한 환경을 깊이 고려한 훌륭한 수준의 보안 장치를 내포하고 있습니다. 다만 물리적 MITM 공격자가 개입 가능한 실질적인 광학 페어링 환경의 허점을 파고드는 **V-01(SAS 충돌) 및 V-02(Stateless Flooding)** 결함은 실제 프로덕션 릴리스 전 설계 수정이 강하게 강제되는 항목입니다.

본 감사 보고서에 기술된 개선책들을 설계에 반영한 후, Goal 0 및 Goal 1 단계에서 테스트 벡터 기반 검증을 성공적으로 마친다면 매우 강력한 오프라인 보안 전송 체계를 완성할 수 있을 것입니다.
