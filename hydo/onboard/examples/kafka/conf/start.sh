#!/bin/sh
# start.sh <node id>: the command of node n<id> in the apache/kafka image. It writes the node's
# properties, formats the log directory on the first start (KRaft, one cluster id for the three
# nodes), and starts Kafka in the foreground.
set -e
id=$1
# the image has no /opt/kafka/logs: Kafka's own log files and the GC log go to the service's /tmp
export LOG_DIR=/tmp/kafka-logs
mkdir -p $LOG_DIR
P=/tmp/server.properties
cat /etc/hydo/kafka/server.properties > $P
echo "node.id=$id" >> $P
echo "advertised.listeners=PLAINTEXT://n$id:9092" >> $P
[ -n "$HYDO_KAFKA_EXTRA" ] && printf '%s\n' $HYDO_KAFKA_EXTRA >> $P
if [ ! -f /var/lib/kafka/data/logs/meta.properties ]; then
  /opt/kafka/bin/kafka-storage.sh format --ignore-formatted -t MkU3OEVBNTcwNTJENDM2Qk -c $P
fi
exec /opt/kafka/bin/kafka-server-start.sh $P
