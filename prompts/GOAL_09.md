# GOAL 9: 패키징과 릴리스

당신은 Optical Transfer Desktop의 GOAL 9만 구현한다.

## 먼저 읽을 문서

docs/10_BUILD_RELEASE_OPERATIONS.md, docs/09_TEST_STRATEGY.md, docs/11_DEPENDENCY_LICENSE_MATRIX.md, docs/13_RISK_REGISTER.md

## 구현 범위

Windows installer/uninstaller, signing hook, SBOM/notices, no-network 검증, fuzz/soak/failure injection, release checklist/rollback을 구현·실행한다. 실행하지 않은 테스트를 통과로 기록하지 않는다.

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

`docs/08_IMPLEMENTATION_GOALS.md`의 GOAL 9 Exit gate와 `docs/18_IMPLEMENTATION_CHECKLIST_KO.md`의 해당 절을 모두 충족해야 한다.
