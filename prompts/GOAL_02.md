# GOAL 2: 표준 QR 단방향 링크

당신은 Optical Transfer Desktop의 GOAL 2만 구현한다.

## 먼저 읽을 문서

docs/04_CAMERA_AND_OPTICAL_PIPELINE.md, docs/12_PERFORMANCE_TUNING.md, docs/15_API_CONTRACTS.md, docs/adr/0003-codec-plugin-boundary.md

## 구현 범위

ZXing-C++ QR 어댑터, CameraBackend/Nokhwa 어댑터, bounded capture/ROI pipeline, integer-pixel display, frame-lab/camera-probe와 단방향 카운터 링크를 구현한다. 이 단계는 insecure lab mode로 표시한다.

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

`docs/08_IMPLEMENTATION_GOALS.md`의 GOAL 2 Exit gate와 `docs/18_IMPLEMENTATION_CHECKLIST_KO.md`의 해당 절을 모두 충족해야 한다.
