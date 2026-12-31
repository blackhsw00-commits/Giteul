//! 공정(Phasing): 객체의 생성·철거 단계와 뷰의 공정 필터

use crate::i18n::tr;
use crate::model::Project;
use serde::{Deserialize, Serialize};

/// 객체의 공정. 기록이 없으면 신축
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// 기존, 남김
    Existing,
    /// 기존, 이번 공사에서 철거
    Demolished,
}

pub fn label(phase: Option<Phase>) -> &'static str {
    match phase {
        None => tr("New construction", "신축"),
        Some(Phase::Existing) => tr("Existing", "기존"),
        Some(Phase::Demolished) => tr("Demolished", "철거"),
    }
}

/// 뷰가 보여 줄 공정
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhaseFilter {
    #[default]
    All,
    /// 공사 전: 기존과 철거할 객체
    Before,
    /// 철거 도면: 기존과 철거, 철거를 빨간색으로
    Demolition,
    /// 완료 후: 남는 기존과 신축
    Completed,
    /// 신축만
    NewOnly,
}

impl PhaseFilter {
    pub const ALL: [PhaseFilter; 5] =
        [PhaseFilter::All, PhaseFilter::Before, PhaseFilter::Demolition, PhaseFilter::Completed, PhaseFilter::NewOnly];

    pub fn label(self) -> &'static str {
        match self {
            PhaseFilter::All => tr("Show all", "모두 표시"),
            PhaseFilter::Before => tr("Existing condition", "공사 전"),
            PhaseFilter::Demolition => tr("Demolition", "철거"),
            PhaseFilter::Completed => tr("Completed", "완료 후"),
            PhaseFilter::NewOnly => tr("New only", "신축만"),
        }
    }

    pub fn shows(self, phase: Option<Phase>) -> bool {
        match self {
            PhaseFilter::All => true,
            PhaseFilter::Before | PhaseFilter::Demolition => phase.is_some(),
            PhaseFilter::Completed => phase != Some(Phase::Demolished),
            PhaseFilter::NewOnly => phase.is_none(),
        }
    }

    /// 공정에 따른 표시 색. None이면 원래 색
    pub fn tint(self, phase: Option<Phase>) -> Option<[u8; 3]> {
        match (self, phase?) {
            // 공사 전 모습에서는 모두 원래 색
            (PhaseFilter::Before, _) => None,
            (_, Phase::Existing) => Some([125, 125, 132]),
            (_, Phase::Demolished) => Some([225, 80, 70]),
        }
    }
}

impl Project {
    pub fn phase_of(&self, id: u64) -> Option<Phase> {
        self.phasing.get(&id).copied()
    }

    pub fn set_phase(&mut self, ids: &[u64], phase: Option<Phase>) {
        for &id in ids.iter().filter(|id| self.element(**id).is_some()).collect::<Vec<_>>() {
            match phase {
                Some(p) => self.phasing.insert(id, p),
                None => self.phasing.remove(&id),
            };
        }
    }

    /// 공정 필터 때문에 보이지 않는 객체
    pub fn hidden_by_phase(&self, filter: PhaseFilter) -> Vec<u64> {
        self.elements.iter().map(|e| e.id).filter(|&id| !filter.shows(self.phase_of(id))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_show_the_right_objects_and_old_files_open() {
        let mut p = crate::link::tests::walls(3);
        let ids: Vec<u64> = p.elements.iter().map(|e| e.id).collect();
        assert!(!serde_json::to_string(&p).unwrap().contains("phasing"));
        p.set_phase(&ids[..1], Some(Phase::Existing));
        p.set_phase(&[ids[1], 999_999], Some(Phase::Demolished));
        assert_eq!(p.phasing.len(), 2);
        assert_eq!(p.hidden_by_phase(PhaseFilter::All), Vec::<u64>::new());
        assert_eq!(p.hidden_by_phase(PhaseFilter::Before), vec![ids[2]]);
        assert_eq!(p.hidden_by_phase(PhaseFilter::Completed), vec![ids[1]]);
        assert_eq!(p.hidden_by_phase(PhaseFilter::NewOnly), vec![ids[0], ids[1]]);
        let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved, p);
        p.set_phase(&ids, None);
        assert!(p.phasing.is_empty());
    }
}
