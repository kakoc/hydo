// The doctest of `spill_pool::channel` (datafusion/physical-plan/src/spill/spill_pool.rs, the
// example that issue 20027 reports), as a program of its own: the same code, with the hidden
// lines shown and one line that prints the count before the assertion. build-test.sh copies this
// file into datafusion/physical-plan/examples/ of each checkout and builds it there, so it uses
// the crate's own dev-dependencies, as the doctest does.
use std::sync::Arc;
use arrow::array::{ArrayRef, Int32Array};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use datafusion_execution::runtime_env::RuntimeEnv;
use futures::StreamExt;

use datafusion_physical_plan::spill::spill_pool;
use datafusion_physical_plan::spill::SpillManager; // Re-exported for doctests
use datafusion_physical_plan::metrics::{ExecutionPlanMetricsSet, SpillMetrics};

#[tokio::main]
async fn main() -> datafusion_common::Result<()> {
    // Setup for the example (typically comes from TaskContext in production)
    let env = Arc::new(RuntimeEnv::default());
    let metrics = SpillMetrics::new(&ExecutionPlanMetricsSet::new(), 0);
    let schema = Arc::new(Schema::new(vec![Field::new("a", DataType::Int32, false)]));
    let spill_manager = Arc::new(SpillManager::new(env, metrics, schema.clone()));

    // Create channel with 1MB file size limit
    let (writer, mut reader) = spill_pool::channel(1024 * 1024, spill_manager);

    // Spawn writer and reader concurrently; writer wakes reader via wakers
    let writer_task = tokio::spawn(async move {
        for i in 0..5 {
            let array: ArrayRef = Arc::new(Int32Array::from(vec![i; 100]));
            let batch = RecordBatch::try_new(schema.clone(), vec![array]).unwrap();
            writer.push_batch(&batch)?;
        }
        // Explicitly drop writer to finalize the spill file and wake the reader
        drop(writer);
        datafusion_common::Result::<()>::Ok(())
    });

    let reader_task = tokio::spawn(async move {
        let mut batches_read = 0;
        while let Some(result) = reader.next().await {
            let _batch = result?;
            batches_read += 1;
        }
        datafusion_common::Result::<usize>::Ok(batches_read)
    });

    let (writer_res, reader_res) = tokio::join!(writer_task, reader_task);
    writer_res
        .map_err(|e| datafusion_common::DataFusionError::Execution(e.to_string()))??;
    let batches_read = reader_res
        .map_err(|e| datafusion_common::DataFusionError::Execution(e.to_string()))??;

    println!("batches_read: {batches_read}");
    assert_eq!(batches_read, 5);
    Ok(())
}
