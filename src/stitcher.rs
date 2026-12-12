//! 連続フレームの重なり位置を行ごとの特徴量で求めて縦に連結する（スクロールキャプチャ用）

const BANDS: usize = 24;
pub const MAX_HEIGHT: usize = 40_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub height: usize,
    pub frames: usize,
    pub lost_track: bool,
    pub is_full: bool,
}

#[derive(Default)]
pub struct Stitcher {
    width: usize,
    frame_height: usize,
    result: Vec<u8>,
    result_rows: usize,
    has_last: bool,
    last_features: Vec<f32>,
    frames: usize,
}

impl Stitcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// RGBA（上から下への行順）のフレームを追加する
    pub fn add(&mut self, px: Vec<u8>, w: usize, h: usize) -> Status {
        if !self.has_last || w != self.width || h != self.frame_height {
            self.width = w;
            self.frame_height = h;
            self.last_features = features(&px, w, h);
            self.result = px;
            self.result_rows = h;
            self.has_last = true;
            self.frames = 1;
            return self.status(false);
        }

        let f = features(&px, w, h);
        // 変化なし
        if rows_diff(&self.last_features, 0, &f, 0, h, 4, f32::MAX) < 0.3 {
            return self.status(false);
        }

        // 固定ヘッダー / フッター（位置が変わらない行）を検出
        let mut header = 0;
        while header < h / 3 && row_diff(&self.last_features, header, &f, header) < 0.5 {
            header += 1;
        }
        let mut footer = 0;
        while footer < h / 3
            && row_diff(&self.last_features, h - 1 - footer, &f, h - 1 - footer) < 0.5
        {
            footer += 1;
        }
        let top = header;
        let bottom = h - footer;
        let mid = bottom - top;
        let min_overlap = 24.max(mid / 8);
        if mid <= min_overlap + 1 {
            return self.status(true);
        }

        // A[top + dy + i] == B[top + i] となる dy を探す
        let mut best_dy = 0;
        let mut best_err = f32::MAX;
        for dy in 1..=(mid - min_overlap) {
            let err = rows_diff(
                &self.last_features,
                top + dy,
                &f,
                top,
                mid - dy,
                2,
                best_err,
            );
            if err < best_err {
                best_err = err;
                best_dy = dy;
            }
        }
        if best_dy == 0 || best_err >= 2.5 {
            return self.status(true);
        }

        // 結果の末尾（= 前フレームの最下行）からフッター分を除き、新しい行 + フッターを追加
        let row_bytes = w * 4;
        self.result_rows -= footer;
        self.result.truncate(self.result.len() - footer * row_bytes);
        let from = bottom - best_dy;
        self.result
            .extend_from_slice(&px[from * row_bytes..h * row_bytes]);
        self.result_rows += h - from;

        self.last_features = f;
        self.frames += 1;
        self.status(false)
    }

    pub fn status(&self, lost: bool) -> Status {
        Status {
            height: self.result_rows,
            frames: self.frames,
            lost_track: lost,
            is_full: self.result_rows >= MAX_HEIGHT,
        }
    }

    /// 連結結果（RGBA, 幅, 高さ）
    pub fn into_result(self) -> Option<(Vec<u8>, usize, usize)> {
        (self.result_rows > 0 && self.width > 0).then_some((
            self.result,
            self.width,
            self.result_rows,
        ))
    }
}

/// 各行を BANDS 個の帯に分け、帯ごとの平均輝度を特徴量にする
fn features(px: &[u8], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; h * BANDS];
    for y in 0..h {
        let row = y * w * 4;
        for b in 0..BANDS {
            let x0 = b * w / BANDS;
            let x1 = (x0 + 1).max((b + 1) * w / BANDS);
            let mut sum = 0usize;
            for x in x0..x1.min(w) {
                let i = row + x * 4;
                sum += px[i] as usize * 3 + px[i + 1] as usize * 6 + px[i + 2] as usize;
            }
            out[y * BANDS + b] = sum as f32 / ((x1 - x0) * 10) as f32;
        }
    }
    out
}

fn row_diff(a: &[f32], ra: usize, b: &[f32], rb: usize) -> f32 {
    let a = &a[ra * BANDS..(ra + 1) * BANDS];
    let b = &b[rb * BANDS..(rb + 1) * BANDS];
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / BANDS as f32
}

/// 行範囲の平均差分。limit を超えた時点で打ち切る
fn rows_diff(
    a: &[f32],
    ra: usize,
    b: &[f32],
    rb: usize,
    count: usize,
    step: usize,
    limit: f32,
) -> f32 {
    if count == 0 {
        return f32::MAX;
    }
    let samples = count.div_ceil(step);
    let budget = limit * samples as f32;
    let mut total = 0f32;
    let mut i = 0;
    while i < count {
        total += row_diff(a, ra + i, b, rb + i);
        if total > budget {
            return f32::MAX;
        }
        i += step;
    }
    total / samples as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 行ごとに異なる模様の「ページ」を作り、そこから窓を切り出す
    fn page(w: usize, h: usize) -> Vec<u8> {
        let mut px = vec![0u8; w * h * 4];
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
                let v = ((seed >> 16) & 0xff) as u8;
                let i = (y * w + x) * 4;
                px[i] = v;
                px[i + 1] = v.wrapping_add((y % 256) as u8);
                px[i + 2] = (x % 256) as u8;
                px[i + 3] = 255;
            }
        }
        px
    }

    fn window(page: &[u8], w: usize, top: usize, h: usize) -> Vec<u8> {
        page[top * w * 4..(top + h) * w * 4].to_vec()
    }

    #[test]
    fn stitches_scrolled_frames_into_the_full_page() {
        let (w, ph, fh) = (64, 600, 200);
        let p = page(w, ph);
        let mut s = Stitcher::new();
        for top in [0, 80, 160, 260, 400] {
            let st = s.add(window(&p, w, top, fh), w, fh);
            assert!(!st.lost_track, "lost track at {top}");
        }
        let (out, ow, oh) = s.into_result().unwrap();
        assert_eq!(ow, w);
        assert_eq!(oh, 600);
        assert_eq!(out, p);
    }

    #[test]
    fn unchanged_frame_is_ignored() {
        let (w, fh) = (32, 120);
        let p = page(w, fh);
        let mut s = Stitcher::new();
        s.add(p.clone(), w, fh);
        let st = s.add(p, w, fh);
        assert_eq!(st.frames, 1);
        assert_eq!(st.height, fh);
    }
}
