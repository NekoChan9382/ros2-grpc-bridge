use crate::robot::{
    PublishResponse, QoS, SubscribeRequest, TopicMessage, qo_s::Profile,
    ros_bridge_server::RosBridge,
};
use crate::ros::topic_manager::{TopicError, TopicManager};
use rclrs::QoSProfile;
use std::pin::Pin;
use std::sync::Arc;
use tokio_stream::wrappers::{BroadcastStream, errors::BroadcastStreamRecvError};
use tokio_stream::{Stream, StreamExt};
use tonic::{Request, Response, Status};

pub struct BridgeServer {
    pub topics: Arc<TopicManager>,
}

fn qos_profile(qos: Option<QoS>) -> Result<QoSProfile, Status> {
    let value = qos.map_or(Profile::Unspecified as i32, |qos| qos.profile);
    match Profile::try_from(value) {
        Ok(Profile::Unspecified | Profile::Default) => Ok(QoSProfile::topics_default()),
        Ok(Profile::SensorData) => Ok(QoSProfile::sensor_data_default()),
        Err(_) => Err(Status::invalid_argument(format!(
            "unknown QoS profile: {value}"
        ))),
    }
}

fn topic_status(error: TopicError) -> Status {
    match error {
        TopicError::QosMismatch(message) => Status::failed_precondition(message),
        TopicError::InvalidArgument(message) => Status::invalid_argument(message),
    }
}

#[tonic::async_trait]
impl RosBridge for BridgeServer {
    async fn publish(
        &self,
        request: Request<TopicMessage>,
    ) -> Result<Response<PublishResponse>, Status> {
        let request = request.into_inner();
        let qos = qos_profile(request.qos)?;
        self.topics
            .publish(&request.topic, &request.r#type, &request.json, qos)
            .map_err(topic_status)?;
        Ok(Response::new(PublishResponse {
            success: true,
            msg: "published".into(),
        }))
    }

    type SubscribeStream = Pin<Box<dyn Stream<Item = Result<TopicMessage, Status>> + Send>>;

    async fn subscribe(
        &self,
        request: Request<SubscribeRequest>,
    ) -> Result<Response<Self::SubscribeStream>, Status> {
        let request = request.into_inner();
        let qos = qos_profile(request.qos)?;
        let receiver = self
            .topics
            .subscribe(&request.topic, &request.r#type, qos)
            .map_err(topic_status)?;
        let stream = BroadcastStream::new(receiver).filter_map(|result| match result {
            Ok(message) => Some(Ok(TopicMessage {
                topic: message.topic.clone(),
                r#type: message.msg_type.clone(),
                json: message.json.clone(),
                qos: None,
            })),
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                eprintln!("gRPC subscriber lagged; skipped {skipped} messages");
                None
            }
        });
        Ok(Response::new(Box::pin(stream)))
    }
}
