//! من قائمة تعليمات أهدافها مؤشرات إلى بايتات: تحسين القفزات، وحذف ما لا يصل إليه التنفيذ.

use dad_bytecode::{Action, LineTable, Op, TryRange};
use dad_span::Span;

/// مكان في الشيفرة سنعرفه لاحقاً.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(pub u32);

#[derive(Clone, Copy, Debug)]
pub struct Ins {
    pub op: Op,
    /// رقم [`Label`] في القفزات.
    pub arg: u32,
    /// أول مكان في `spans` وعدد الأماكن.
    pub spans: (u32, u32),
}

/// نطاق محمي بأرقام التعليمات.
pub struct Range {
    pub start: usize,
    pub end: usize,
    pub depth: u32,
    /// هدف `Catch` هنا رقم [`Label`].
    pub action: Action,
}

#[derive(Default)]
pub struct Draft {
    pub ins: Vec<Ins>,
    pub spans: Vec<Span>,
    /// مكان كل علامة، برقم التعليمة.
    pub labels: Vec<usize>,
    pub ranges: Vec<Range>,
    pub body_start: usize,
}

pub struct Assembled {
    pub code: Vec<u8>,
    pub lines: LineTable,
    pub exceptions: Vec<TryRange>,
    pub body_start: u32,
}

impl Draft {
    pub fn assemble(mut self) -> Assembled {
        self.thread_jumps();
        let alive = self.reachable();
        self.keep(&alive);
        self.encode()
    }

    fn target(&self, i: usize) -> usize {
        self.labels[self.ins[i].arg as usize]
    }

    /// قفزة إلى قفزة تصبح قفزة إلى الهدف الأخير.
    fn thread_jumps(&mut self) {
        for i in 0..self.ins.len() {
            if self.ins[i].op == Op::Loop || !self.ins[i].op.jumps() {
                continue;
            }
            let mut to = self.target(i);
            let mut steps = 0;
            // الحد يمنع الدوران في قفزات تشير إلى بعضها.
            while self.ins.get(to).is_some_and(|x| x.op == Op::Jump) && steps < 100 {
                to = self.target(to);
                steps += 1;
            }
            // القفزات الأمامية لا ترجع إلى الخلف.
            if steps > 0 && to > i {
                self.labels.push(to);
                self.ins[i].arg = self.labels.len() as u32 - 1;
            }
        }
    }

    fn reachable(&self) -> Vec<bool> {
        let mut alive = vec![false; self.ins.len()];
        let mut work = vec![0];
        while let Some(mut i) = work.pop() {
            while i < alive.len() && !alive[i] {
                alive[i] = true;
                if self.ins[i].op.jumps() {
                    work.push(self.target(i));
                }
                for r in &self.ranges {
                    if let (true, Action::Catch(l)) = ((r.start..r.end).contains(&i), r.action) {
                        work.push(self.labels[l as usize]);
                    }
                }
                if self.ins[i].op.ends() {
                    break;
                }
                i += 1;
            }
        }
        // قفزة إلى التعليمة التالية لا تفعل شيئاً.
        for i in 0..alive.len() {
            if alive[i] && self.ins[i].op == Op::Jump {
                let to = self.target(i);
                if to > i && alive[i + 1..to].iter().all(|a| !a) {
                    alive[i] = false;
                }
            }
        }
        alive
    }

    fn keep(&mut self, alive: &[bool]) {
        // مكان كل تعليمة بعد الحذف. المحذوفة تأخذ مكان أول باقية بعدها.
        let mut place = Vec::with_capacity(alive.len() + 1);
        let mut n = 0;
        for a in alive {
            place.push(n);
            n += usize::from(*a);
        }
        place.push(n);
        let mut i = 0;
        self.ins.retain(|_| {
            i += 1;
            alive[i - 1]
        });
        let moved = |i: usize| place[i.min(alive.len())];
        self.labels.iter_mut().for_each(|l| *l = moved(*l));
        for r in &mut self.ranges {
            (r.start, r.end) = (moved(r.start), moved(r.end));
        }
        self.ranges.retain(|r| r.start < r.end);
        self.body_start = moved(self.body_start);
    }

    fn encode(self) -> Assembled {
        // حجم كل تعليمة يعتمد على بُعد هدفها، والبُعد على الأحجام. نكبّر حتى نستقر.
        let mut wide = vec![false; self.ins.len()];
        let at = loop {
            let mut at = Vec::with_capacity(self.ins.len() + 1);
            let mut n = 0u32;
            for (i, w) in self.ins.iter().zip(&wide) {
                at.push(n);
                n += size(i.op) + if *w { size(Op::Extended) } else { 0 };
            }
            at.push(n);
            let mut stable = true;
            for (i, w) in wide.iter_mut().enumerate() {
                if !*w && self.operand(i, &at) > u32::from(u16::MAX) {
                    *w = true;
                    stable = false;
                }
            }
            if stable {
                break at;
            }
        };
        let mut code = Vec::with_capacity(at[self.ins.len()] as usize);
        let mut lines = LineTable::default();
        for (i, ins) in self.ins.iter().enumerate() {
            let (first, count) = (ins.spans.0 as usize, ins.spans.1 as usize);
            lines.add(at[i], &self.spans[first..first + count]);
            let arg = self.operand(i, &at);
            if wide[i] {
                code.push(Op::Extended as u8);
                code.extend(((arg >> 16) as u16).to_le_bytes());
            }
            code.push(ins.op as u8);
            if size(ins.op) > 1 {
                code.extend((arg as u16).to_le_bytes());
            }
        }
        let exceptions = self.ranges.iter().map(|r| TryRange {
            start: at[r.start],
            end: at[r.end],
            depth: r.depth,
            action: match r.action {
                Action::Catch(l) => Action::Catch(at[self.labels[l as usize]]),
                other => other,
            },
        });
        Assembled {
            exceptions: exceptions.collect(),
            body_start: at[self.body_start],
            code,
            lines,
        }
    }

    fn operand(&self, i: usize, at: &[u32]) -> u32 {
        let ins = &self.ins[i];
        if ins.op.jumps() {
            at[self.target(i)].abs_diff(at[i + 1])
        } else {
            ins.arg
        }
    }
}

fn size(op: Op) -> u32 {
    if op.operand() == dad_bytecode::Operand::None {
        1
    } else {
        3
    }
}
