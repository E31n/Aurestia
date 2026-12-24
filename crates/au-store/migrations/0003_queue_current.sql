-- A song that is gone takes its queue entries along. When one of them was playing, the queue goes on with the entry that
-- followed it in play order, from its beginning.
CREATE TRIGGER queue_items_current AFTER DELETE ON queue_items
WHEN (SELECT current_ordinal FROM queues WHERE id = old.queue_id) = old.ordinal
BEGIN
    UPDATE queues
    SET current_ordinal = (SELECT ordinal FROM queue_items WHERE queue_id = old.queue_id AND play_order > old.play_order ORDER BY play_order LIMIT 1),
        position_ms = 0
    WHERE id = old.queue_id;
END;
