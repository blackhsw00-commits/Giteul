# 기틀 (Giteul)

Rust로 만드는 취미용 3D 건축 모델링 프로그램입니다. 전체 계획은 [PLAN.md](PLAN.md)에 있습니다.

- 프로젝트 파일: `.gtl`
- 패밀리 파일: `.gfa`
- 실행 파일: Releases (Windows 64비트, Intel Mac, Apple Silicon Mac). Apple Silicon용은 다음 릴리스부터 포함됩니다.
- 포함 글꼴: 나눔고딕 (SIL Open Font License, `assets/NanumGothic-OFL.txt`)

## 조작법 (0.1.0)

| 작업 | 조작 |
|---|---|
| 벽 / 문 / 창 | WA / DR / WN |
| 바닥 / 지붕 / 그리드 / 레벨 | SB / RF / GR / LL |
| 이동 / 복사 / 회전 / 대칭 / 삭제 | MV / CO / RO / MM / DE |
| 선택 모드 / 전체 보기 | MD 또는 Esc / ZF |
| 길이 지정 | 그리는 중 숫자 입력 후 Enter |
| 문·창 반전 | Space |
| 되돌리기 / 저장 / 열기 | Ctrl(⌘)+Z / S / O |
| 평면 확대·이동 | 휠 / 오른쪽·가운데 드래그 |
| 3D 회전 / 이동 | 드래그 / Shift+드래그 |

처음 살펴볼 때는 File > Open Sample을 사용합니다.

## 패밀리 편집기 (0.2.0)

| 기능 | 사용 방법 |
|---|---|
| 편집기 열기 | Family 탭 > `Family Editor` |
| 새 패밀리 | 탁자(가구·일반), 문, 창 템플릿 |
| 파라미터 | 값 또는 수식 입력, 유형별 값 저장 |
| 참조 평면 | 위치에 수식 입력, EQ 대칭 평면 쌍 추가 |
| 솔리드·보이드 | 각 면을 참조 평면에 잠금 |
| 저장 / 로드 | `.gfa` 저장, `프로젝트에 로드`, `패밀리 로드` |
| 구성요소 배치 | `CM`, Space 90° 회전 |

## 곡면·챔퍼 (0.3.0)

| 기능 | 사용 방법 |
|---|---|
| 호·원 그리기 | 벽·바닥·지붕 도구의 특성에서 `직선 / 호 / 원` 선택 |
| 회전 형상 | 패밀리 솔리드의 `형태`: 원기둥, 원뿔대, 구, 단면 편집 |
| 챔퍼 | `챔퍼` 크기와 `세그먼트` (1: 모따기, 2 이상: 둥근 모서리) |

제한: 보이드는 직육면체·압출·원기둥 솔리드를 수직으로 자릅니다. 블렌드·스윕·구·원뿔 보이드는 높이를 나눈 마디로 근사합니다. 블렌드·스윕·회전 모양의 솔리드는 자르지 않습니다.

## 화면 언어 (0.4.0)

기본 언어는 영어입니다. File > Options(OP)에서 변경하며 다음 실행에도 유지됩니다.

## 지형 (0.5.0)

| 기능 | 사용 방법 |
|---|---|
| 지형 생성 | Site 탭 > `Terrain` (256 m x 256 m, 1 m 격자, 시드·높낮이 지정) |
| 지형 유형 | Edit Terrain 특성에서 `Hills`·`Mountain`·`Plain`·`Coast` 선택 후 `Regenerate` |
| 해수면 | `Sea level` 체크와 높이 입력 (해안 유형은 0 mm로 켜짐) |
| 청크 | `Chunks`에서 32 m 청크를 켜거나 끄기 |
| 편집 (`TE`) | 3D 뷰에서 드래그: 올리기, 내리기, 평탄화, 부드럽게 |
| 건물 패드 (`BP`) | 평면에서 경계를 그리면 그 안의 지형을 절토·성토 |
| 평면 뷰 | 1 m 등고선 (5 m마다 진하게) |

## 0.6.0 화면 개편

- 리본을 탭(Architecture, Site, Family, Modify)으로 나누고 선택한 탭의 도구만 표시합니다. 객체를 선택하면 Modify 탭이 열립니다.
- 파일 작업과 옵션(언어 포함)은 File 메뉴에 있습니다.
- 단축키는 도구 단추에 마우스를 올리면 표시됩니다.
- 디자인 값은 `src/theme.rs`에 모았습니다.

## 0.7.0 단면, 입면, 일람표

- View 탭 > Section: 평면에서 두 점을 클릭하면 단면이 생깁니다. 선의 왼쪽을 바라봅니다. 단면선을 두 번 클릭하면 뷰가 열립니다.
- 입면·단면에 레벨과 그리드를 표시합니다.
- View 탭 > Schedules: 카테고리별 일람표와 CSV 내보내기
- 단면은 단면선의 두 끝 사이만 보입니다.
- 기둥(CL), 직선 계단(ST): 바로 위 레벨까지 올라갑니다.
- 지붕을 선택하고 Slope를 입력하면 경사 지붕이 됩니다. 변의 체크를 해제하면 박공이 됩니다. 볼록한 경계만 지원합니다.
- 치수(DI): 두 점과 치수선 위치를 클릭합니다. 벽·그리드 끝이나 기둥에 붙인 치수는 객체를 따라갑니다.
- 룸(RM): 벽으로 닫힌 곳을 클릭하면 벽 안쪽 면적이 표시됩니다.
- File > Export Plan DXF: 현재 평면을 DXF(mm)로 내보냅니다.
- File > Export 3D OBJ: 모델을 OBJ(m, Y 위)로 내보냅니다. 3ds Max 등에서 열 수 있습니다.
- 바뀐 내용은 1분마다 `autosave.gtl`에 저장되며 File > Recover Autosave로 복구합니다.
- 바닥 개구부(SO): 두 모서리를 클릭합니다. Shaft(모든 층)를 켜면 그 자리를 품는 모든 바닥·천장을 뚫습니다. 나중에 그린 바닥은 뚫지 않습니다.
- 보(BM): 두 점을 클릭합니다. 이어 그리며 Esc로 끝냅니다. 윗면은 바로 위 레벨 높이이고, 속성에서 참조 레벨·높이 간격띄우기, 유형에서 폭·춤을 바꿉니다.
- 난간(RL): 경로를 클릭하고 Enter.
- 계단: 속성에서 With landings를 고르면 꺾이는 점마다 참이 생깁니다.
- 경사 지붕은 직각으로 꺾인 ㄱ·ㄷ·T자 경계도 지원합니다.
- Modify 탭: Array(AR), Trim to Corner(TR), Split(SL), Offset(OF). 벽 편집은 직선 벽만 지원합니다.
- 커튼월: 벽 유형에서 Curtain Wall을 고릅니다. Edit Type에서 그리드 간격을 바꿉니다. 벽 특성의 `Grid Lines`에서 선을 하나씩 추가·이동·삭제합니다.
- 룸 일람표: View > Schedules > Room
- 천장(CG): 바닥처럼 경계를 그립니다. 레벨에서 2600 높이에 놓이며 속성에서 바꿉니다.
- 재료 색: Edit Type > Material color
- 시트: View > New Sheet. 속성에서 Add View로 평면·입면·단면을 배치하고 끌어서 옮깁니다. Export PDF는 현재 시트, Export All Sheets는 모든 시트를 한 파일로 냅니다. 한글은 글꼴을 파일에 넣지 않고 보는 프로그램의 글꼴을 씁니다.
- DXF 밑그림: File > Import DXF. ASCII DXF의 선·폴리선·원·호·블록·문자를 현재 평면에 가져와 따라 그립니다(끝점 스냅). 평면 특성에서 위치·각도·앞뒤를 바꾸고 ×로 제거합니다.
- Split(SL)·Offset(OF)은 곡선 벽에도 적용됩니다.
- Align(AL): 기준선을 클릭한 뒤 벽 면을 클릭해 맞춥니다. Match Type(MA): 원본을 클릭한 뒤 바꿀 객체를 클릭합니다.
- 화면 스타일(Wireframe·Hidden Line·Solid·Consistent Colors), 직교 투영, 그림자, 단면 상자는 3D 뷰 위 막대에서 바꿉니다.
- 임시 숨기기 HH, 격리 HI, 해제 HR. 고정 PN, 해제 UP. Ctrl+C/Ctrl+V, Modify > Paste to Level.
- 문자 TX, 문·창 태그(View > Tag All), 거리·면적 측정 ME.
- 바닥 개구부 SO(두 모서리 클릭, 직사각형). 경사로는 Stair 도구에서 유형을 Ramp로 바꿔 시작점과 끝점을 클릭합니다.

### 곡선 벽 Trim, 그룹, IFC, 표면 무늬

- Trim to Corner(TR)는 곡선 벽에도 적용됩니다.
- 그룹: 여러 요소 선택 후 GP, 해제는 UG. 하나를 선택하면 그룹 전체가 선택됩니다.
- File → Export IFC…: IFC4 파일로 내보냅니다. 지형은 제외됩니다.
- 유형 편집의 Surface pattern: 벽돌, 타일, 나무, 콘크리트. 3D의 Solid, Consistent Colors에서 표시됩니다.

### 렌더링

조명(`Ceiling Light`)은 렌더링에서 점광원이 됩니다. 렌더링 창에서 해 + 인공 조명, 해만, 인공 조명만을 선택합니다.

3D 뷰 위의 Render… 버튼. 현재 시점을 광선 추적으로 그려 PNG로 저장합니다. 태양 방향은 3D 뷰의 그림자 설정(Sun)을 따릅니다. 해상도 3종, 품질 3종.

### Clash Detective

View 탭 → Clash Detective. 검사를 추가하고 Selection A·B(전체, 분류, 선택한 객체), 유형(Hard, Clearance, 중복), 허용치를 정한 뒤 Run을 누릅니다. 결과를 누르면 3D에서 A는 빨강, B는 초록으로 표시하고 나머지는 윤곽선만 그립니다. 다시 실행해도 검토·승인 상태와 메모는 남고, 없어진 충돌은 Resolved가 됩니다. Group by object는 같은 객체가 걸린 결과를 묶고, 그룹의 상태를 한 번에 바꿀 수 있습니다. Report…에서 HTML 또는 CSV로 저장합니다.

### 모델 검사

View 탭 → Model Check. 중복 ID, 없는 호스트·레벨·패밀리·유형 참조, 잘못된 좌표와 치수, 벽 결합, 문·창 위치, 바닥·지붕 경계, 참조 평면과 구속, 재료·층, IFC 속성, 마크를 검사합니다. 결과를 누르면 객체를 선택하고 평면 또는 3D에서 위치를 보여 줍니다. Preview Fix는 수정 전후 값을 먼저 보여 주며, Apply 후에는 Undo로 되돌릴 수 있습니다. Repair File…은 손상되어 열리지 않는 .gtl의 사본을 복구해 새 프로젝트로 엽니다(원본은 바꾸지 않음).

### 이슈 (BCF)

View 탭 → Issues. 지금 3D 화면의 카메라, 선택, 숨김, 단면 상자, 레드라인, 스크린샷으로 이슈를 만들고 상태·담당자·기한·주석을 관리합니다. Clash Detective의 결과에서 Create BCF Issue로 연결합니다. BCF 2.1·3.0을 가져오고 내보냅니다. 형식 선택과 확인 절차는 [docs/BCF.md](docs/BCF.md)를 참고하십시오.

### 모델 비교

View 탭 → Compare. 이전 버전(IFC 또는 GTL)을 열거나 Keep current로 지금 상태를 보관하면, 지금 프로젝트(또는 다른 파일)와 비교합니다. 추가·삭제·위치·형상·유형·속성 변경을 색으로 구분해 3D에 표시하고, 목록에서 고르면 그 객체로 이동합니다. 삭제된 객체와 바뀌기 전 모습은 선으로 그립니다. GUID가 달라진 객체는 유형·모양·위치로 연결합니다. 목록은 CSV로 저장합니다.

### 저장 뷰포인트

View 탭 → Viewpoints → Save Viewpoint. 시점, 표시 설정, 단면 상자, 숨긴 객체를 저장합니다. 목록에서 누르면 되돌아갑니다. Redline을 켜고 끌면 화면에 선을 그립니다. 선은 저장한 시점에서만 보입니다.

### 세트

View 탭 → Sets. Save Selection은 고른 객체를 저장합니다. New Search는 분류·패밀리·유형·레벨·마크·주석 조건을 저장하며, 모델이 바뀌면 결과도 바뀝니다. Clash Detective의 Selection A·B에서 세트를 고를 수 있습니다.

### TimeLiner

View 탭 → TimeLiner. 작업마다 시작·종료일, 유형(시공·철거·가설), 연결할 객체(현재 선택, 세트, 분류)를 정합니다. Play를 누르거나 날짜 막대를 끌면 3D에 그 날짜의 모습이 나타납니다. 시공 중은 초록, 철거 중은 빨강, 가설은 노랑입니다.

### Walk(보행)

3D 뷰 위의 Walk 단추. 눈높이 1.6 m에서 걸어 다닙니다. 왼쪽 끌기로 이동·회전, 오른쪽 끌기로 둘러보기, WASD·방향키 이동, Shift 빠르게, Q/E 위·아래, Esc 종료. Gravity는 바닥·계단·지형 위를 걷게 하고, Collision은 벽을 통과하지 못하게 합니다(문은 지나갑니다).

### IFC 속성 매핑

File → IFC Property Mapping…에서 탭으로 구분한 텍스트 파일을 불러옵니다. 내용은 프로젝트에 저장되고 IFC 내보내기에 반영됩니다.

```
PropertySet:	My_Pset	I	IfcWall,IfcSlab
	FireName	Text	Type Name
	Thick	Length	Thickness
```

형식은 Text, Length, Real, Integer, Boolean입니다. 원본은 Mark, Comments, Type Name, Family, Thickness, Width, Height 또는 패밀리 매개변수 이름입니다.

### DWG

File → Import DXF/DWG: DWG를 평면 밑그림으로 가져옵니다. Export Plan DXF/DWG: 저장 창에서 DWG를 고르면 AutoCAD 2018 형식으로 저장합니다. 변환에는 acadrust(MPL-2.0)를 씁니다.

### 모델 추가

File → Append Model (IFC, GTL)…: IFC 파일이나 다른 기틀 프로젝트의 형상을 참조용으로 불러옵니다(수정 불가). 기틀 프로젝트는 측량 좌표를 맞춰 놓습니다. Clash Detective의 검사 대상으로 고를 수 있습니다. 평면에는 선으로, 3D와 렌더링에는 입체로 표시합니다. IFC는 원점끼리 맞추며, 벽의 문·창 구멍 빼기는 적용하지 않습니다.

### 옵션과 단축키

File → Options… 또는 OP, KS. 언어, 객체 스냅(끝점·중간점·직교·길이 단위), 자동 저장 간격, 단축키(두 글자 영문)를 바꿉니다. settings.json에 저장됩니다.

### 매개변수

패밀리 편집기의 매개변수에 단위(길이·면적·체적·수)를 지정합니다. `Inst.`를 체크하면 인스턴스 매개변수가 되어 배치한 객체의 속성에서 값을 바꿉니다. `Duplicate`로 유형을 복제합니다.

### 편집 시 확인

벽 길이를 바꾸면 벽을 따라 그린 바닥 경계가 함께 바뀝니다. 문·창이 벽을 벗어나거나 삭제되면 경고합니다. 잠긴 치수를 어기는 편집은 되돌립니다.

## 제한 사항

[docs/REVIEW.md](docs/REVIEW.md)의 "현재 제한 사항"을 참고하십시오. 통합 시나리오는 [docs/SCENARIO.md](docs/SCENARIO.md)에 있습니다.

