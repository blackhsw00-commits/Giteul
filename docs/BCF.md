# BCF 지원

## 2.1과 3.0 비교

| 항목 | BCF 2.1 | BCF 3.0 |
|---|---|---|
| 도구 지원 | 폭넓음 (Navisworks·Revit용 BCF 애드인, Procore 등) | 일부 도구부터 |
| 원근 카메라 화각 | 45~60도 | 0~180도, 화면 비율 필수 |
| 주석·뷰포인트 위치 | Markup 바로 아래 | Topic 안 |
| 상태·유형 | 선택 | 필수, extensions.xml에 목록 |
| 구현 난이도 | 비슷함 | 비슷함 |

결정: 가져오기는 둘 다, 내보내기는 2.1을 기본으로 하고 3.0을 선택할 수 있게 함.

## 구현 상태

| 기능 | 상태 |
|---|---|
| 가져오기·내보내기 (2.1, 3.0) | 구현 (파일 대화상자는 화면 미검증) |
| 제목, 설명, 담당자, 상태, 유형, 우선순위, 라벨, 기한, 주석 | 구현 (라벨은 화면에서 편집 불가) |
| 카메라, 선택, 숨김 | 구현 |
| 단면 상자 | 축에 나란한 여섯 면만 |
| 레드라인 | 구현. 파일에는 목표점 면의 3D 선으로 저장 |
| 스크린샷 | 구현 (가로 1024 이하 PNG) |
| 객체 색 (Coloring) | 파일 읽기·쓰기만. 화면에는 표시하지 않음 |
| Clash 결과 연결 | 구현 |
| 추가 모델(IFC·GTL 링크)의 객체 연결 | 미구현 |
| 첨부 문서, BIM Snippet, 관련 이슈, BCF API(서버) | 미구현 (가져오면 버림) |

객체는 기틀이 IFC로 내보낼 때와 같은 GlobalId로 가리킵니다. 좌표는 IFC와 같은 측량 좌표(m)입니다.

## 확인한 것

- 샘플 두 파일이 buildingSMART 공식 XSD 검사를 통과
- 별도 라이브러리(IfcOpenShell bcf-client)로 두 파일을 읽음
- buildingSMART BCF-XML의 2.1·3.0 예제 파일 124개를 모두 읽음

상용 BCF 프로그램에서 여는 것은 **미검증**입니다.

## 확인 절차 (다른 프로그램)

1. `docs/samples/sample.ifc`를 BCF 호환 프로그램(예: BIMcollab Zoom, Solibri, Navisworks의 BCF 애드인)으로 엽니다.
2. `docs/samples/sample-2.1.bcf`를 가져옵니다 (3.0 지원 도구는 `sample-3.0.bcf`도).
3. 확인 항목: 이슈 2개, 첫 이슈의 제목·담당자·상태·주석, 뷰포인트 2개의 시점, 선택 객체 2개, 빨간 선 2개, 단면.
4. 그 프로그램에서 상태나 주석을 바꿔 BCF로 저장한 뒤, 기틀에서 `sample.gtl`을 열고 가져와 반영되는지 확인합니다.

샘플의 스크린샷은 자리 표시용 회색 그림입니다.

## 개발자용

```
GITEUL_BCF_OUT=docs/samples cargo test bcf::tests::write_samples
GITEUL_BCF_IN=<BCF 파일 폴더> cargo test bcf::tests::read_external -- --nocapture
tools/check_bcf.sh 파일.bcf <BCF-XML 저장소의 Schemas 폴더>
```
