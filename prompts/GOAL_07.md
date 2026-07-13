# GOAL 7: 중단 후 재개

당신은 Optical Transfer Desktop의 GOAL 7만 구현한다.

## 먼저 읽을 문서

docs/06_STATE_MACHINES_AND_DATA_MODEL.md, schemas/resume-journal.schema.json, docs/05_SECURITY_THREAT_MODEL.md

## 구현 범위

versioned crash-safe journal, stale partial 탐색, fresh secure session resume, per-stream resume capability, Windows DPAPI 기반 ResumeSecretStore, capability/manifest/file fingerprint 검증, verified-block reconciliation을 구현한다. journal에는 traffic key, ephemeral private key, raw capability를 저장하지 않는다.

## 작업 규칙

1. 현재 코드와 테스트를 먼저 검사하고 가정을 명시한다.
2. 파일 단위의 짧은 계획을 먼저 제시한다.
3. 이 GOAL 범위를 벗어난 기능을 선행 구현하지 않는다.
4. typed error, bounded queue/allocation, cancellation, redacted logging 규칙을 지킨다.
5. wire/persisted/IPC 형식 변경 시 관련 명세와 벡터를 같은 변경에 포함한다.
6. 새 의존성은 공식 출처와 라이선스를 확인한다.
7. 테스트를 추가하고 실제 검증 명령을 실행한다.
8. 종료 시 변경 파일, 실제 명령 결과, 보안 영향, 미검증 하드웨어 항목, 다음 GOAL의 선행조건을 보고한다.

## 완료 기준

`docs/08_IMPLEMENTATION_GOALS.md`의 GOAL 7 Exit gate와 `docs/18_IMPLEMENTATION_CHECKLIST_KO.md`의 해당 절을 모두 충족해야 한다.
