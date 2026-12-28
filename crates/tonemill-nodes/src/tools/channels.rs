//! The channels that a tool gets.

/// Takes as many channels as a tool was made for, and panics if there are more or fewer, or if
/// they are not equally long.
pub(super) struct Channels<I> {
    channels: I,
    samples: Option<usize>,
}

impl<I: Iterator> Channels<I> {
    pub(super) fn new(channels: impl IntoIterator<IntoIter = I>) -> Self {
        Self {
            channels: channels.into_iter(),
            samples: None,
        }
    }

    /// For channels of this length.
    pub(super) fn with_length(samples: usize, channels: impl IntoIterator<IntoIter = I>) -> Self {
        Self {
            samples: Some(samples),
            ..Self::new(channels)
        }
    }

    pub(super) fn next<S>(&mut self) -> I::Item
    where
        I::Item: AsRef<[S]>,
    {
        let channel = self.channels.next().expect("a channel is missing");
        let length = channel.as_ref().len();
        let samples = *self.samples.get_or_insert(length);
        assert_eq!(length, samples, "samples in a channel");
        channel
    }

    /// Ends after the last channel.
    pub(super) fn end(mut self) {
        assert!(self.channels.next().is_none(), "too many channels");
    }
}
