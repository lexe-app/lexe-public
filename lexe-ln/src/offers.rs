use lightning::{
    blinded_path::message::OffersContext,
    onion_message::{
        messenger::{MessageSendInstructions, Responder, ResponseInstruction},
        offers::{OffersMessage, OffersMessageHandler},
    },
};

/// Lexe's [`OffersMessageHandler`]. Passes offers messages to `inner` (the
/// channel manager).
pub struct OffersHandler<OMH> {
    inner: OMH,
}

impl<OMH> OffersHandler<OMH> {
    pub fn new(inner: OMH) -> Self {
        Self { inner }
    }
}

impl<OMH: OffersMessageHandler> OffersMessageHandler for OffersHandler<OMH> {
    fn handle_message(
        &self,
        message: OffersMessage,
        context: Option<OffersContext>,
        responder: Option<Responder>,
    ) -> Option<(OffersMessage, ResponseInstruction)> {
        self.inner.handle_message(message, context, responder)
    }

    fn release_pending_messages(
        &self,
    ) -> Vec<(OffersMessage, MessageSendInstructions)> {
        self.inner.release_pending_messages()
    }
}
