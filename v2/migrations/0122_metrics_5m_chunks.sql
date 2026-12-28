-- The 5-minute averages lay uncompressed for up to 17 days: 7 days after the end of a
-- chunk of 10 days. With 25,000 ports that is 60 GB. Chunks of 2 days, compressed 2 days
-- later, make it 14 GB at most. Chunks that are there stay as they are.
SELECT set_chunk_time_interval('metrics_5m', INTERVAL '2 days');
SELECT remove_compression_policy('metrics_5m');
SELECT add_compression_policy('metrics_5m', compress_after => INTERVAL '2 days');
