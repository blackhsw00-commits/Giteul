#!/usr/bin/env python3
"""Giteul이 내보낸 IFC·BCF를 외부 라이브러리(IfcOpenShell, bcf-client)로 검사한다.

사용법:
  pip install ifcopenshell bcf-client
  GITEUL_INTEROP=/tmp/interop cargo test --locked write_interop_samples -- --ignored
  python3 tools/verify_interop.py /tmp/interop
"""
import json
import logging
import math
import sys
from pathlib import Path

import ifcopenshell
import ifcopenshell.geom
import ifcopenshell.util.element
import ifcopenshell.validate

failures = []


def check(ok, message):
    print(("PASS " if ok else "FAIL ") + message)
    if not ok:
        failures.append(message)


class Collect(logging.Handler):
    def __init__(self):
        super().__init__()
        self.records = []

    def emit(self, record):
        self.records.append(record.getMessage())


def verify_ifc(folder, expected):
    model = ifcopenshell.open(str(folder / "model.ifc"))
    log = logging.getLogger("validate")
    log.setLevel(logging.INFO)
    log.propagate = False
    collected = Collect()
    log.addHandler(collected)
    ifcopenshell.validate.validate(model, log, express_rules=True)
    for line in collected.records[:10]:
        print("     ", line.replace("\n", " ")[:300])
    check(not collected.records, f"IFC {model.schema} 스키마·EXPRESS 규칙 (위반 {len(collected.records)}건)")

    ids = [x.GlobalId for x in model.by_type("IfcRoot")]
    check(len(ids) == len(set(ids)), f"GlobalId 중복 없음 ({len(ids)}개)")
    products = {x.GlobalId: x for x in model.by_type("IfcElement")}
    missing = [g for g in expected["boxes"] if g not in products]
    check(not missing, f"형상이 있는 객체가 모두 있음 (누락 {len(missing)})")

    settings = ifcopenshell.geom.settings()
    settings.set("use-world-coords", True)
    east, north, up, angle = expected["location"]
    sin, cos = math.sin(math.radians(angle)), math.cos(math.radians(angle))
    worst = 0.0
    for guid, (low, high) in expected["boxes"].items():
        if guid not in products:
            continue
        shape = ifcopenshell.geom.create_shape(settings, products[guid])
        verts = shape.geometry.verts
        points = []
        for i in range(0, len(verts), 3):
            # IfcOpenShell은 미터로 돌려준다. 측량 위치와 진북 회전을 되돌려 프로젝트 좌표로 비교한다.
            x, y, z = (v * 1000.0 for v in verts[i : i + 3])
            x, y, z = x - east, y - north, z - up
            points.append((x * cos + y * sin, -x * sin + y * cos, z))
        for axis in range(3):
            values = [p[axis] for p in points]
            worst = max(worst, abs(min(values) - low[axis]), abs(max(values) - high[axis]))
    check(worst < 1.0, f"객체 {len(expected['boxes'])}개의 위치·회전·기울기 (최대 오차 {worst:.4f} mm)")

    parts = [g for g in expected["selection"][-2:]]
    for guid in parts:
        if guid not in products:
            check(False, f"공유 구성요소 {guid} 없음")
            continue
        psets = ifcopenshell.util.element.get_psets(products[guid])
        values = psets.get("Pset_Giteul", {})
        ok = {"Family", "Reference", "Component", "Parent", "Width"} <= set(values) and values.get("Parent") in products
        check(ok, f"공유 구성요소 속성과 상위 객체 참조 ({guid})")
    typed = [p for p in products.values() if "Pset_Giteul" in ifcopenshell.util.element.get_psets(p)]
    check(len(typed) >= len(expected["boxes"]) - 1, f"Pset_Giteul 속성 ({len(typed)}개 객체)")
    return set(products)


def verify_bcf(folder, expected, guids, name, version):
    if version == 2:
        from bcf.v2.bcfxml import BcfXml
    else:
        from bcf.v3.bcfxml import BcfXml
    path = folder / name
    bcf = BcfXml.load(path)
    topics = list(bcf.topics.values())
    check(len(topics) == 1, f"{name}: 토픽 읽기")
    topic = topics[0]
    check(topic.topic.title == "Interop 확인", f"{name}: 제목")
    markup = topic.markup
    comments = markup.comment if version == 2 else (markup.topic.comments.comment if markup.topic.comments else [])
    check([c.comment for c in comments] == ["마크업 <확인>"], f"{name}: 댓글")
    views = list(topic.viewpoints.values())
    check(len(views) == 1, f"{name}: 뷰포인트")
    info = views[0].visualization_info
    selection = info.components.selection
    listed = selection.component if selection is not None else []
    found = [c.ifc_guid for c in listed]
    check(sorted(found) == sorted(expected["selection"]), f"{name}: 선택 컴포넌트 {len(found)}개")
    check(all(g in guids for g in found), f"{name}: 컴포넌트 GUID가 IFC 객체와 일치")

    camera = info.perspective_camera
    check(camera is not None, f"{name}: 원근 카메라")
    if camera is None:
        return
    east, north, up, angle = expected["location"]
    sin, cos = math.sin(math.radians(angle)), math.cos(math.radians(angle))

    def world(p):
        return (p[0] * cos - p[1] * sin + east, p[0] * sin + p[1] * cos + north, p[2] + up)

    eye, target = world(expected["eye"]), world(expected["target"])
    # BCF 2.1은 화각을 45~60도로 제한한다. 앱의 화각(40도)은 45도로 쓰고,
    # 목표점에서 보이는 범위가 같도록 눈을 가까이 옮기는 것이 정상이다.
    fov = 45.0 if version == 2 else 40.0
    check(abs(camera.field_of_view - fov) < 1e-6, f"{name}: 화각 {camera.field_of_view}도")
    scale = math.tan(math.radians(20.0)) / math.tan(math.radians(fov / 2.0))
    eye = tuple(t + (e - t) * scale for e, t in zip(eye, target))
    at = camera.camera_view_point
    direction = camera.camera_direction
    # BCF 좌표는 미터다.
    error = max(abs(v * 1000.0 - e) for v, e in zip((at.x, at.y, at.z), eye))
    check(error < 1.0, f"{name}: 카메라 위치 (오차 {error:.4f} mm)")
    length = math.dist(eye, target)
    wanted = [(t - e) / length for t, e in zip(target, eye)]
    error = max(abs(v - w) for v, w in zip((direction.x, direction.y, direction.z), wanted))
    check(error < 1e-4, f"{name}: 카메라 방향 (오차 {error:.6f})")


def main():
    folder = Path(sys.argv[1])
    expected = json.loads((folder / "expected.json").read_text())
    print("IfcOpenShell", ifcopenshell.version)
    guids = verify_ifc(folder, expected)
    for name, version in [("issues21.bcfzip", 2), ("issues30.bcfzip", 3)]:
        try:
            verify_bcf(folder, expected, guids, name, version)
        except Exception as error:  # 외부 라이브러리가 읽지 못하면 그 내용을 보고한다.
            check(False, f"{name}: {type(error).__name__}: {str(error)[:600]}")
    print(f"실패 {len(failures)}")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
