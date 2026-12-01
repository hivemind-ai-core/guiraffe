//! Waveform gates: a scroll or zoom repaint picks a mip level and reduces at most one column
//! per pixel into a reused buffer, so it allocates nothing however long the asset is.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};

use guiraffe_geometry::axis::Axis;
use guiraffe_timeline::{WaveformPeaks, waveform::Column};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Ten seconds of stereo at 48 kHz, peaks every 64 frames, mip factor 4.
fn peaks() -> WaveformPeaks {
    let frames = 480_000;
    let l: Vec<f32> = (0..frames).map(|i| ((i as f32) * 0.01).sin()).collect();
    let r: Vec<f32> = l.iter().map(|s| s * 0.5).collect();
    match WaveformPeaks::from_samples(48_000.0, &[&l, &r], 64, 4) {
        Ok(p) => p,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn waveform_scroll_and_zoom_repaints_do_not_allocate() -> anyhow::Result<()> {
    let peaks = peaks();
    let width = 1200.0;
    let mut columns: Vec<Column> = Vec::with_capacity(width as usize + 1);
    let mut axis = Axis::new(0.0, 480_000.0, width);
    axis.zoom_at(0.0, 8.0); // 50 frames per pixel: level 0.
    let (_, counts) = count_allocations(|| {
        for _ in 0..500 {
            axis.pan_px(7.0);
            for ch in 0..peaks.channels() {
                peaks.columns(ch, &axis, &mut columns);
                assert!(columns.len() <= width as usize);
                std::hint::black_box(&columns);
            }
        }
        // Zooming out walks up the mip chain, still in the same buffer.
        for _ in 0..20 {
            axis.zoom_at(600.0, 0.8);
            peaks.columns(0, &axis, &mut columns);
            std::hint::black_box(&columns);
        }
    })?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

#[test]
fn waveform_columns_read_a_bounded_number_of_peaks() {
    // At every zoom the chosen level has peaks no wider than a pixel and fewer than
    // `factor` pixels' worth per column, so the work per repaint follows the width.
    let peaks = peaks();
    let mut axis = Axis::new(0.0, 480_000.0, 1000.0);
    for _ in 0..40 {
        let level = &peaks.levels()[peaks.level_for(axis.scale)];
        let per_column = axis.scale / f64::from(level.frames_per_peak);
        let finest = peaks.level_for(axis.scale) == 0;
        let coarsest = peaks.level_for(axis.scale) == peaks.levels().len() - 1;
        assert!(
            finest || per_column >= 1.0,
            "{per_column} at {}",
            axis.scale
        );
        assert!(
            coarsest || per_column < 4.0,
            "{per_column} at {}",
            axis.scale
        );
        axis.zoom_at(0.0, 0.7);
    }
}
