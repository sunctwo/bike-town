//! 任务 / 目标系统：读取世界统计（全部是持久累积量），推进 6 个阶段性目标并计算得分。

use crate::world::World;

#[derive(Clone, Debug)]
pub struct Objective {
    pub title: &'static str,
    pub hint: &'static str,
    pub target: u32,
    pub progress: u32,
    pub done: bool,
    pub points: u32,
}

pub struct Objectives {
    pub list: Vec<Objective>,
    pub score: u32,
    /// 本次 sync 新完成的目标下标（供界面弹出提示）
    pub newly_done: Vec<usize>,
    /// 全部目标完成后的累计时间（秒）
    pub complete_time: Option<f32>,
}

impl Objectives {
    pub fn new() -> Self {
        Self {
            list: vec![
                Objective { title: "BREACH MAIN HALL", hint: "SMASH THE MAIN TEACHING BUILDING", target: 80, progress: 0, done: false, points: 500 },
                Objective { title: "WRECK THE GYM", hint: "DESTROY THE EAST GYMNASIUM WALLS", target: 70, progress: 0, done: false, points: 400 },
                Objective { title: "CAMPUS CLEANUP", hint: "CRUSH 12 TREES / LAMPS / BENCHES", target: 12, progress: 0, done: false, points: 300 },
                Objective { title: "CAR PARK MAYHEM", hint: "WRECK 3 VEHICLES", target: 3, progress: 0, done: false, points: 350 },
                Objective { title: "AP MULTI-PIERCE", hint: "PIERCE 3 WALLS WITH AP SHELLS", target: 3, progress: 0, done: false, points: 250 },
                Objective { title: "TOTAL DEMOLITION", hint: "BREAK 500 WALL BLOCKS IN TOTAL", target: 500, progress: 0, done: false, points: 800 },
            ],
            score: 0,
            newly_done: Vec::new(),
            complete_time: None,
        }
    }

    #[cfg(test)]
    pub fn total_points(&self) -> u32 {
        self.list.iter().map(|o| o.points).sum()
    }

    pub fn done_count(&self) -> usize {
        self.list.iter().filter(|o| o.done).count()
    }

    pub fn all_done(&self) -> bool {
        self.list.iter().all(|o| o.done)
    }

    /// 当前主目标下标（第一个未完成的目标）；全部完成时返回 None。
    pub fn current(&self) -> Option<usize> {
        self.list.iter().position(|o| !o.done)
    }

    fn progress_of(i: usize, world: &World) -> u32 {
        match i {
            0 => world.building_damage.first().copied().unwrap_or(0),
            1 => world.building_damage.get(2).copied().unwrap_or(0),
            2 => world.props_destroyed,
            3 => world.vehicles_destroyed,
            4 => world.ap_pierces,
            5 => world.walls_broken,
            _ => 0,
        }
    }

    /// 用世界最新统计同步目标，返回本次新完成的目标数（同时记录下标供提示）。
    pub fn sync(&mut self, world: &World, now: f32) -> usize {
        self.newly_done.clear();
        let n = self.list.len();
        for i in 0..n {
            let p = Self::progress_of(i, world);
            let o = &mut self.list[i];
            o.progress = p.min(o.target);
            if !o.done && p >= o.target {
                o.done = true;
                self.newly_done.push(i);
            }
        }
        self.score = self.list.iter().filter(|o| o.done).map(|o| o.points).sum();
        if self.all_done() && self.complete_time.is_none() {
            self.complete_time = Some(now);
        }
        self.newly_done.len()
    }
}

impl Default for Objectives {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Controls, DEFAULT_SEED};

    #[test]
    fn objectives_track_possible_actions() {
        let mut w = World::new(DEFAULT_SEED);
        let mut ob = Objectives::new();
        assert_eq!(ob.list.len(), 6);
        assert_eq!(ob.done_count(), 0);
        assert_eq!(ob.current(), Some(0));
        assert_eq!(ob.sync(&w, 0.0), 0);
        assert_eq!(ob.score, 0);

        // 开一炮炸主楼 → 主楼目标推进
        for _ in 0..90 {
            w.update(1.0 / 60.0, Controls { fire: true, ..Default::default() });
            if w.explosions > 0 {
                break;
            }
        }
        ob.sync(&w, 2.0);
        assert!(ob.list[0].progress > 0);
        assert!(ob.list[5].progress > 0);

        // 机枪连射 → 任务面板不受影响但统计有效
        for _ in 0..60 {
            w.update(1.0 / 60.0, Controls { mg: true, ..Default::default() });
        }
        assert!(w.mg_fired > 0);
        assert!(w.total_blocks > 2000);
    }

    #[test]
    fn completing_objective_awards_points_once() {
        let mut w = World::new(DEFAULT_SEED);
        let mut ob = Objectives::new();
        // 手动推进世界计数，验证目标按阈值完成
        w.props_destroyed = 12;
        w.vehicles_destroyed = 3;
        w.ap_pierces = 3;
        w.building_damage[0] = 90;
        w.building_damage[2] = 75;
        w.walls_broken = 520;
        let new = ob.sync(&w, 10.0);
        assert_eq!(new, 6, "all six objectives should complete");
        assert!(ob.all_done());
        assert!(ob.complete_time.is_some());
        let score = ob.score;
        assert_eq!(score, ob.total_points());
        // 再同步一次不会重复计分
        assert_eq!(ob.sync(&w, 12.0), 0);
        assert_eq!(ob.score, score);
    }
}
