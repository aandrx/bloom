use bloom_ipc::client::ClientError;
use bloom_ipc::ProtocolError;
use bloom_tui::app::SendFailure;

#[test]
fn uncertain_client_errors_produce_uncertain_send_failures() {
    for error in [
        ClientError::Io,
        ClientError::Timeout,
        ClientError::Codec(bloom_ipc::CodecError::InvalidJson),
        ClientError::WrongRequestId,
        ClientError::UnexpectedResponse,
        ClientError::Server(ProtocolError::Protocol),
        ClientError::Server(ProtocolError::Internal),
    ] {
        let failure = SendFailure::from(error);
        assert!(failure.uncertain);
        assert!(failure.message.contains("uncertain"));
        assert!(!failure.message.contains("not sent"));
    }
}
