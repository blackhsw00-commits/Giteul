//! 일람표: 카테고리별 객체 목록과 수량, CSV 내보내기

use crate::i18n::tr;
use crate::model::*;

pub struct Table {
    pub headers: Vec<&'static str>,
    pub rows: Vec<(u64, Vec<String>)>,
    pub total: Vec<String>,
}

impl Table {
    pub fn to_csv(&self) -> String {
        let quote = |s: &str| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
        let line = |cells: &mut dyn Iterator<Item = &str>| cells.map(quote).collect::<Vec<_>>().join(",") + "\r\n";
        // 엑셀에서 한글이 깨지지 않도록 BOM을 붙인다.
        let mut out = String::from("\u{feff}");
        out += &line(&mut self.headers.iter().copied());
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
        Wall => vec![tr("Length (mm)", "길이 (mm)"), tr("Height (mm)", "높이 (mm)"), tr("Area (m²)", "면적 (m²)"), tr("Volume (m³)", "체적 (m³)")],
        Door | Window => vec![tr("Width (mm)", "폭 (mm)"), tr("Height (mm)", "높이 (mm)"), tr("Sill (mm)", "씰 높이 (mm)")],
        Floor | Roof | Pad | Ceiling => vec![tr("Area (m²)", "면적 (m²)"), tr("Volume (m³)", "체적 (m³)")],
        Component => vec![tr("Height Offset (mm)", "높이 간격띄우기 (mm)")],
        Column => vec![tr("Height (mm)", "높이 (mm)"), tr("Volume (m³)", "체적 (m³)")],
        Railing => vec![tr("Length (mm)", "길이 (mm)")],
        Stair => vec![tr("Risers", "챌판 수"), tr("Riser (mm)", "챌판 높이 (mm)"), tr("Tread (mm)", "디딤판 (mm)")],
    });
    headers.extend([tr("Mark", "마크"), tr("Comments", "주석")]);
    // 합계를 내는 열
    let summed: &[usize] = match category { Wall => &[2, 4, 5], Floor | Roof | Pad | Ceiling => &[2, 3], Column => &[3], _ => &[] };
    let mut sums = vec![0.0; headers.len()];
    let mut rows = Vec::new();
    for e in p.elements.iter().filter(|e| p.category_of(e) == category) {
        let Some(t) = p.ty(e.type_id) else { continue };
        let mut row = vec![format!("{} : {}", t.family, t.name)];
        let mut add = |row: &mut Vec<String>, v: f64| {
            sums[row.len()] += v;
            row.push(format!("{v:.2}"));
        };
        match &e.kind {
            Kind::Wall { base, .. } => {
                let (Some(s), Some((z0, z1))) = (p.wall_shape(e.id), p.wall_z(e.id)) else { continue };
                let holes: f64 = p.openings(e.id).iter().map(|(from, to, low, high, _)| (to - from) * (high.min(z1) - low.max(z0)).max(0.0)).sum();
                row.push(level(*base));
                add(&mut row, s.length);
                // 길이는 mm 정수로 표시한다.
                *row.last_mut().unwrap() = mm(s.length);
                row.push(mm(z1 - z0));
                add(&mut row, (s.length * (z1 - z0) - holes) / 1e6);
                add(&mut row, volume(e.id));
            }
            Kind::Opening { host, sill, .. } => {
                let base = match p.element(*host).map(|h| &h.kind) { Some(Kind::Wall { base, .. }) => level(*base), _ => String::new() };
                row.extend([base, mm(t.width), mm(t.height), mm(*sill)]);
            }
            Kind::Floor { level: l, points, .. } | Kind::Roof { level: l, points, .. } | Kind::Pad { level: l, points, .. } => {
                row.push(level(*l));
                let open: f64 = p.holes_of(e.id).map(|h| (h.max - h.min).element_product()).sum();
                add(&mut row, (polygon_area(points).abs() - open) / 1e6);
                add(&mut row, volume(e.id));
            }
            Kind::Component { level: l, offset, .. } => row.extend([level(*l), mm(*offset)]),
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
        rows.push((e.id, row));
    }
    let total = (0..headers.len()).map(|i| {
        if i == 0 { format!("{} {}", tr("Total:", "합계:"), rows.len()) }
        else if summed.contains(&i) { format!("{:.*}", if category == Wall && i == 2 { 0 } else { 2 }, sums[i]) }
        else { String::new() }
    }).collect();
    Table { headers, rows, total }
}

/// 룸 일람표
pub fn rooms(p: &Project) -> Table {
    let mut sum = 0.0;
    let rows: Vec<(u64, Vec<String>)> = p.rooms.iter().map(|r| {
        let level = p.level(r.level).map_or(String::new(), |l| l.name.clone());
        let area = crate::annotate::room_boundary(p, r.level, r.position).map(|b| polygon_area(&b) / 1e6);
        sum += area.unwrap_or(0.0);
        (r.id, vec![r.name.clone(), level, area.map_or_else(|| tr("Not enclosed", "닫히지 않음").into(), |a| format!("{a:.2}"))])
    }).collect();
    let total = vec![format!("{} {}", tr("Total:", "합계:"), rows.len()), String::new(), format!("{sum:.2}")];
    Table { headers: vec![tr("Name", "이름"), tr("Level", "레벨"), tr("Area (m²)", "면적 (m²)")], rows, total }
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
    fn section_cut_of_a_box() {
        let s = Prism::new(1, Category::Floor, vec![glam::DVec2::new(0.0, 0.0), glam::DVec2::new(4000.0, 0.0), glam::DVec2::new(4000.0, 3000.0), glam::DVec2::new(0.0, 3000.0)], 0.0, 150.0);
        let quads = crate::docs::cut_quads(&s, glam::DVec2::new(-1000.0, 1000.0), glam::DVec2::X);
        assert_eq!(quads.len(), 1);
        assert!((quads[0][0].0 - 1000.0).abs() < 1e-6 && (quads[0][1].0 - 5000.0).abs() < 1e-6);
    }
}
