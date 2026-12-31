//! 일람표: 카테고리별 객체 목록과 수량, CSV 내보내기

use crate::i18n::tr;
use crate::model::*;

/// 공유 구성요소 행 표시. 상위 객체의 마크·주석을 여기서 고치지 않는다.
pub const PART_ROW: u64 = 1 << 62;

pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<(u64, Vec<String>)>,
    pub total: Vec<String>,
}

impl Table {
    /// 열로 정렬한다. 두 값이 모두 숫자면 크기 순, 아니면 글자 순
    pub fn sort(&mut self, column: usize, descending: bool) {
        self.rows.sort_by(|a, b| {
            let (x, y) = (a.1.get(column).map_or("", String::as_str), b.1.get(column).map_or("", String::as_str));
            let order = match (x.parse::<f64>(), y.parse::<f64>()) {
                (Ok(x), Ok(y)) => x.total_cmp(&y),
                _ => x.to_lowercase().cmp(&y.to_lowercase()),
            };
            if descending { order.reverse() } else { order }
        });
    }

    pub fn to_csv(&self) -> String {
        let quote = |s: &str| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
        let line = |cells: &mut dyn Iterator<Item = &str>| cells.map(quote).collect::<Vec<_>>().join(",") + "\r\n";
        // 엑셀에서 한글이 깨지지 않도록 BOM을 붙인다.
        let mut out = String::from("\u{feff}");
        out += &line(&mut self.headers.iter().map(String::as_str));
        for (_, r) in &self.rows {
            out += &line(&mut r.iter().map(String::as_str));
        }
        out += &line(&mut self.total.iter().map(String::as_str));
        out
    }
}

pub fn schedule(p: &Project, category: Category) -> Table {
    use Category::*;
    let prisms = p.prisms();
    let volume = |id: u64| prisms.iter().filter(|s| s.owner == id).map(Prism::volume).sum::<f64>() / 1e9;
    let level = |id: u64| p.level(id).map_or(String::new(), |l| l.name.clone());
    let mm = |v: f64| format!("{v:.0}");
    let mut headers = vec![tr("Type", "유형"), tr("Level", "레벨")];
    headers.extend(match category {
        Wall => vec![
            tr("Length (mm)", "길이 (mm)"),
            tr("Height (mm)", "높이 (mm)"),
            tr("Area (m²)", "면적 (m²)"),
            tr("Volume (m³)", "체적 (m³)"),
        ],
        Door | Window => vec![tr("Width (mm)", "폭 (mm)"), tr("Height (mm)", "높이 (mm)"), tr("Sill (mm)", "씰 높이 (mm)")],
        Floor | Roof | Pad | Ceiling => vec![tr("Area (m²)", "면적 (m²)"), tr("Volume (m³)", "체적 (m³)")],
        Component => vec![tr("Height Offset (mm)", "높이 간격띄우기 (mm)")],
        Column => vec![tr("Height (mm)", "높이 (mm)"), tr("Volume (m³)", "체적 (m³)")],
        Beam => vec![tr("Length (mm)", "길이 (mm)"), tr("Volume (m³)", "체적 (m³)")],
        Railing => vec![tr("Length (mm)", "길이 (mm)")],
        Stair => vec![tr("Risers", "챌판 수"), tr("Riser (mm)", "챌판 높이 (mm)"), tr("Tread (mm)", "디딤판 (mm)")],
    });
    headers.extend([tr("Mark", "마크"), tr("Comments", "주석")]);
    // 구성요소는 패밀리 분류를 함께 보인다.
    if category == Component {
        headers.insert(1, tr("Family Category", "패밀리 분류"));
    }
    // 공정을 쓰는 프로젝트만 공정 열을 둔다.
    if !p.phasing.is_empty() {
        headers.push(tr("Phase", "공정"));
    }
    // 합계를 내는 열
    let summed: &[usize] = match category {
        Wall => &[2, 4, 5],
        Floor | Roof | Pad | Ceiling => &[2, 3],
        Column => &[3],
        Beam => &[3],
        _ => &[],
    };
    let mut sums = vec![0.0; headers.len()];
    let mut rows = Vec::new();
    for e in p.elements.iter().filter(|e| p.category_of(e) == category && p.schedule_phase.shows(p.phase_of(e.id))) {
        let Some(t) = p.ty(e.type_id) else { continue };
        let mut row = vec![format!("{} : {}", t.family, t.name)];
        if category == Component {
            row.push(p.family_category(e.type_id).map_or(tr("Built-in", "내장"), |c| c.label()).to_string());
        }
        let mut add = |row: &mut Vec<String>, v: f64| {
            sums[row.len()] += v;
            row.push(format!("{v:.2}"));
        };
        match &e.kind {
            Kind::Wall { base, .. } => {
                let (Some(s), Some((z0, z1))) = (p.wall_shape(e.id), p.wall_z(e.id)) else { continue };
                let holes: f64 =
                    p.openings(e.id).iter().map(|(from, to, low, high, _)| (to - from) * (high.min(z1) - low.max(z0)).max(0.0)).sum();
                let crossed: f64 = p.wall_gaps(e.id).iter().map(|g| (g.to - g.from) * (g.z1.min(z1) - g.z0.max(z0)).max(0.0)).sum();
                row.push(level(*base));
                add(&mut row, s.length);
                // 길이는 mm 정수로 표시한다.
                *row.last_mut().unwrap() = mm(s.length);
                row.push(mm(z1 - z0));
                add(&mut row, (s.length * (z1 - z0) + p.gable_area(e.id) - holes - crossed) / 1e6);
                add(&mut row, volume(e.id));
            }
            Kind::Opening { host, sill, .. } => {
                let base = match p.element(*host).map(|h| &h.kind) {
                    Some(Kind::Wall { base, .. }) => level(*base),
                    _ => String::new(),
                };
                row.extend([base, mm(t.width), mm(t.height), mm(*sill)]);
            }
            Kind::Floor { level: l, points, .. } | Kind::Roof { level: l, points, .. } | Kind::Pad { level: l, points, .. } => {
                row.push(level(*l));
                let open: f64 = p.holes_of(e.id).map(|h| (h.max - h.min).element_product()).sum();
                add(&mut row, (polygon_area(points).abs() - open) / 1e6);
                add(&mut row, volume(e.id));
            }
            Kind::Component { level: l, offset, .. } => row.extend([level(*l), mm(*offset)]),
            Kind::Beam { level: l, a, b, .. } => {
                row.extend([level(*l), mm(a.distance(*b))]);
                add(&mut row, volume(e.id));
            }
            Kind::Column { level: l, .. } => {
                row.extend([level(*l), mm(p.rise(*l))]);
                add(&mut row, volume(e.id));
            }
            Kind::Railing { level: l, points, .. } => row.extend([level(*l), mm(points.windows(2).map(|w| w[0].distance(w[1])).sum())]),
            Kind::Stair { level: l, .. } => {
                let (n, riser) = p.stair_steps(*l);
                if t.family == RAMP {
                    // 경사로에는 챌판이 없다.
                    row.extend([level(*l), "-".into(), "-".into(), "-".into()]);
                } else {
                    row.extend([level(*l), n.to_string(), format!("{riser:.1}"), mm(TREAD)]);
                }
            }
        }
        let remark = p.remarks.get(&e.id).cloned().unwrap_or_default();
        row.extend([remark.mark, remark.comments]);
        if !p.phasing.is_empty() {
            row.push(crate::phase::label(p.phase_of(e.id)).to_string());
        }
        rows.push((e.id, row));
    }
    // 공유 중첩 패밀리는 구성요소 일람표에 따로 올린다.
    if category == Component {
        for e in p.elements.iter().filter(|e| p.schedule_phase.shows(p.phase_of(e.id))) {
            let Some(host) = p.ty(e.type_id).filter(|t| t.source != 0) else { continue };
            for part in p.parts(e.id).iter().filter(|x| x.nested.shared) {
                let mut row = vec![format!("{} : {}", part.family.name, part.type_name), part.family.category.label().to_string()];
                row.extend([
                    match &e.kind {
                        Kind::Component { level: l, .. } => level(*l),
                        _ => String::new(),
                    },
                    String::new(),
                    String::new(),
                    format!("{}: {} #{} / {}", tr("In", "상위"), host.family, e.id, part.nested.name),
                ]);
                if !p.phasing.is_empty() {
                    row.push(crate::phase::label(p.phase_of(e.id)).to_string());
                }
                rows.push((e.id | PART_ROW, row));
            }
        }
    }
    let total = (0..headers.len())
        .map(|i| {
            if i == 0 {
                format!("{} {}", tr("Total:", "합계:"), rows.len())
            } else if summed.contains(&i) {
                format!("{:.*}", if category == Wall && i == 2 { 0 } else { 2 }, sums[i])
            } else {
                String::new()
            }
        })
        .collect();
    let mut table = Table { headers: headers.into_iter().map(str::to_string).collect(), rows, total };
    crate::params::extend_schedule(p, category, &mut table);
    table
}

/// 층별 재료 물량: 벽·바닥·천장·지붕을 유형과 층으로 묶어 면적과 체적을 낸다.
pub fn materials(p: &Project) -> Table {
    let names = [tr("Structure", "구조"), tr("Substrate", "바탕"), tr("Insulation", "단열"), tr("Finish", "마감")];
    let mut rows = Vec::new();
    let mut total_volume = 0.0;
    for category in [Category::Wall, Category::Floor, Category::Ceiling, Category::Roof] {
        let table = schedule(p, category);
        let column = if category == Category::Wall { 4 } else { 2 };
        let mut areas: std::collections::BTreeMap<u64, f64> = Default::default();
        for (id, row) in &table.rows {
            let Some(e) = p.element(*id) else { continue };
            *areas.entry(e.type_id).or_default() += row[column].parse::<f64>().unwrap_or(0.0);
        }
        for (type_id, area) in areas {
            let Some(t) = p.ty(type_id).filter(|t| t.family != CURTAIN) else { continue };
            let layers = if t.layers.is_empty() { vec![Layer { function: 0, thickness: t.thickness }] } else { t.layers.clone() };
            for (i, layer) in layers.iter().enumerate() {
                let volume = area * layer.thickness / 1000.0;
                total_volume += volume;
                rows.push((
                    type_id,
                    vec![
                        format!("{} : {}", t.family, t.name),
                        format!("{}", i + 1),
                        names[(layer.function as usize).min(3)].to_string(),
                        format!("{:.0}", layer.thickness),
                        format!("{area:.2}"),
                        format!("{volume:.2}"),
                    ],
                ));
            }
        }
    }
    let total = vec![
        format!("{} {}", tr("Total:", "합계:"), rows.len()),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        format!("{total_volume:.2}"),
    ];
    Table {
        headers: vec![
            tr("Type", "유형").to_string(),
            tr("Layer", "층").to_string(),
            tr("Function", "기능").to_string(),
            tr("Thickness (mm)", "두께 (mm)").to_string(),
            tr("Area (m²)", "면적 (m²)").to_string(),
            tr("Volume (m³)", "체적 (m³)").to_string(),
        ],
        rows,
        total,
    }
}

/// 룸 일람표
pub fn rooms(p: &Project) -> Table {
    let mut sum = 0.0;
    let rows: Vec<(u64, Vec<String>)> = p
        .rooms
        .iter()
        .map(|r| {
            let level = p.level(r.level).map_or(String::new(), |l| l.name.clone());
            let area = crate::annotate::room_boundary(p, r.level, r.position).map(|b| polygon_area(&b) / 1e6);
            sum += area.unwrap_or(0.0);
            (r.id, vec![r.name.clone(), level, area.map_or_else(|| tr("Not enclosed", "닫히지 않음").into(), |a| format!("{a:.2}"))])
        })
        .collect();
    let total = vec![format!("{} {}", tr("Total:", "합계:"), rows.len()), String::new(), format!("{sum:.2}")];
    Table {
        headers: vec![tr("Name", "이름").to_string(), tr("Level", "레벨").to_string(), tr("Area (m²)", "면적 (m²)").to_string()],
        rows,
        total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_schedule_subtracts_openings() {
        let p = crate::sample_project();
        let walls = schedule(&p, Category::Wall);
        assert_eq!(walls.rows.len(), 4);
        for (_, r) in &walls.rows {
            let gross = r[2].parse::<f64>().unwrap() * r[3].parse::<f64>().unwrap() / 1e6;
            assert!(r[4].parse::<f64>().unwrap() <= gross + 0.01);
        }
        assert!(walls.total[4].parse::<f64>().unwrap() > 0.0);
        assert_eq!(walls.to_csv().lines().count(), 6);
    }

    #[test]
    fn takeoff_splits_layers() {
        let mut p = crate::sample_project();
        let wall = p.elements.iter().find(|e| p.category_of(e) == Category::Wall).unwrap().type_id;
        let single = materials(&p).rows.len();
        p.types.iter_mut().find(|t| t.id == wall).unwrap().layers =
            vec![Layer { function: 3, thickness: 20.0 }, Layer { function: 0, thickness: 180.0 }];
        let split = materials(&p);
        assert_eq!(split.rows.len(), single + 1);
    }

    #[test]
    fn section_cut_of_a_box() {
        let s = Prism::new(
            1,
            Category::Floor,
            vec![
                glam::DVec2::new(0.0, 0.0),
                glam::DVec2::new(4000.0, 0.0),
                glam::DVec2::new(4000.0, 3000.0),
                glam::DVec2::new(0.0, 3000.0),
            ],
            0.0,
            150.0,
        );
        let quads = crate::docs::cut_quads(&s, glam::DVec2::new(-1000.0, 1000.0), glam::DVec2::X);
        assert_eq!(quads.len(), 1);
        assert!((quads[0][0].0 - 1000.0).abs() < 1e-6 && (quads[0][1].0 - 5000.0).abs() < 1e-6);
    }

    #[test]
    fn tables_sort_numbers_and_text() {
        let row = |id: u64, a: &str, b: &str| (id, vec![a.to_string(), b.to_string()]);
        let mut t = Table {
            headers: vec!["a".to_string(), "b".to_string()],
            rows: vec![row(1, "b", "900"), row(2, "A", "1000"), row(3, "c", "20")],
            total: vec![],
        };
        let ids = |t: &Table| t.rows.iter().map(|r| r.0).collect::<Vec<_>>();
        t.sort(1, false);
        assert_eq!(ids(&t), [3, 1, 2]);
        t.sort(0, true);
        assert_eq!(ids(&t), [3, 1, 2]);
        t.sort(0, false);
        assert_eq!(ids(&t), [2, 1, 3]);
    }

    #[test]
    fn schedules_and_ifc_follow_phasing() {
        let mut p = crate::link::tests::walls(3);
        let id = p.elements[0].id;
        assert_eq!(schedule(&p, Category::Wall).rows.len(), 3);
        p.set_phase(&[id], Some(crate::phase::Phase::Demolished));
        let all = schedule(&p, Category::Wall);
        assert_eq!(all.headers.len(), all.rows[0].1.len());
        p.schedule_phase = crate::phase::PhaseFilter::Completed;
        assert_eq!(schedule(&p, Category::Wall).rows.len(), 2);
        assert!(crate::ifc::export(&p).contains("IFCLABEL('DEMOLISH')"));
    }
}
