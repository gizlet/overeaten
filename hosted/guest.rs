#![allow(dead_code)]

#[path = "../src/game.rs"]
mod game;
#[path = "../src/level.rs"]
mod level;
#[path = "../src/rules.rs"]
mod rules;
#[path = "../src/tasks.rs"]
mod tasks;

use game::{Controls, Round, V2};
use std::cell::RefCell;

const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const CONFIRM: i32 = 1 << 4;
const BACK: i32 = 1 << 5;
const START: i32 = 1 << 13;

struct Table {
    meal: Option<Round>,
    previous: i32,
    pixels: Vec<u32>,
}

fn color(rgb: u32) -> u32 {
    u32::from_le_bytes([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255])
}

fn disc(frame: &mut [u32], center: V2, radius: i32, rgb: u32) {
    let cx = (center.x / 5.0) as i32;
    let cy = (center.y / 5.0) as i32;
    for row in (cy - radius).max(0)..=(cy + radius).min(HEIGHT as i32 - 1) {
        for col in (cx - radius).max(0)..=(cx + radius).min(WIDTH as i32 - 1) {
            if (col - cx).pow(2) + (row - cy).pow(2) <= radius.pow(2) {
                frame[row as usize * WIDTH + col as usize] = color(rgb);
            }
        }
    }
}

impl Table {
    fn frame(&mut self, buttons: i32, left_x: f32, left_y: f32, dt: f32) -> *const u32 {
        let pressed = buttons & !self.previous;
        self.previous = buttons;
        let finished = self.meal.as_ref().is_some_and(|meal| meal.outcome.is_some());
        if pressed & BACK != 0 || (finished && pressed & CONFIRM != 0) {
            self.meal = None;
        } else if let Some(meal) = &mut self.meal {
            let held = |bit: u32| ((buttons as u32 >> bit) & 1) as f32;
            let mut direction = V2::new(left_x, left_y);
            if direction.len() < 0.15 {
                direction = V2::new(held(3) - held(2), held(1) - held(0)).norm();
            }
            meal.update(dt, Controls { mx: direction.x, my: direction.y, eat: pressed & CONFIRM != 0 });
            if pressed & START != 0 && meal.can_leave() {
                meal.close();
            }
        } else if pressed & CONFIRM != 0 {
            self.meal = Some(Round::new(0, 0, 7));
        }
        self.pixels.fill(color(0x142127));
        if let Some(meal) = &self.meal {
            if let Some(outcome) = meal.outcome {
                let mark = if outcome.won() { 0x57d4bb } else { 0xca5b50 };
                disc(&mut self.pixels, V2::new(800., 600.), 35, 0xeee2cf);
                disc(&mut self.pixels, V2::new(800., 600.), 26, mark);
                return self.pixels.as_ptr();
            }
            for belt in &meal.layout.belts {
                for step in (0..belt.perimeter() as usize).step_by(8) {
                    disc(&mut self.pixels, belt.point(step as f32).0, 6, 0x815946);
                }
            }
            for obstacle in &meal.layout.obstacles {
                if let level::Shape::Circle { x, y, r: radius } = obstacle.shape {
                    disc(&mut self.pixels, V2::new(x, y), (radius / 5.).ceil() as i32, 0x658953);
                }
            }
            for plate in meal.plates.iter().filter(|plate| meal.visible(plate)) {
                disc(&mut self.pixels, meal.plate_pos(plate), 3, rules::DISHES[plate.dish].hue.plate());
            }
            disc(&mut self.pixels, meal.player.pos, 5, 0x57d4bb);
            let width = (meal.fullness.clamp(0., 150.) * 2.) as usize;
            for row in self.pixels.chunks_exact_mut(WIDTH).skip(224).take(4) {
                row[10..310].fill(color(0x434644));
                row[10..10 + width].fill(color(if meal.danger.is_some() { 0xe0524a } else { 0xf1c959 }));
                row[10 + (rules::RULES.red_line * 2.) as usize] = color(0xffdad4);
            }
        } else {
            disc(&mut self.pixels, V2::new(800., 600.), 30, 0xd59667);
            disc(&mut self.pixels, V2::new(800., 600.), 22, 0xeee2cf);
            disc(&mut self.pixels, V2::new(800., 600.), 12, 0xca5b50);
        }
        self.pixels.as_ptr()
    }
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(Table {
        meal: None, previous: 0, pixels: vec![0; WIDTH * HEIGHT]
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gizlet_frame_v1(
    buttons: i32,
    left_x: f32,
    left_y: f32,
    _right_x: f32,
    _right_y: f32,
    _left_trigger: f32,
    _right_trigger: f32,
    dt: f32,
) -> *const u32 {
    TABLE.with_borrow_mut(|table| table.frame(buttons, left_x, left_y, dt))
}
