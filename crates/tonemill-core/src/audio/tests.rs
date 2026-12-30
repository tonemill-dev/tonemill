use super::*;

/// In a whole buffer, and in a stretch of it.
#[test]
fn what_is_no_number_is_mended_in_every_channel() {
    for frames in [0..8, 2..5] {
        for channel in [0, 1] {
            let mut buffer = AudioBuffer::<f64>::new(2, 8);
            let mut all = buffer.write(0..8);
            all.channels_mut().for_each(|samples| samples.fill(1.0));
            assert!(mend(&mut buffer, &frames));
            for (place, fault) in [(3, f64::NAN), (4, f64::INFINITY)] {
                let mut all = buffer.write(0..8);
                let samples = all.channels_mut().nth(channel);
                samples.expect("there are two")[place] = fault;
            }
            assert!(!mend(&mut buffer, &frames), "channel {channel}");
            let mut expected = [[1.0; 8]; 2];
            expected[channel][3..5].fill(0.0);
            let mended = buffer.read(0..8);
            assert!(
                mended
                    .channels()
                    .eq(expected.iter().map(|samples| &samples[..]))
            );
        }
    }
}
