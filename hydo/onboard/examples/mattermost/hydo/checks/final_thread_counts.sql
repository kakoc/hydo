-- hydo-msg: each thread's reply count equals its replies that are not deleted, and every root post with a reply has a thread
-- (the thread of a deleted root post keeps its count and gets a ThreadDeleteAt)
SELECT t.postid, t.replycount, count(p.id)
FROM threads t LEFT JOIN posts p ON p.rootid = t.postid AND p.deleteat = 0
WHERE coalesce(t.threaddeleteat, 0) = 0
GROUP BY t.postid, t.replycount
HAVING t.replycount <> count(p.id)
UNION ALL
SELECT p.rootid, -1, count(*)
FROM posts p LEFT JOIN threads t ON t.postid = p.rootid
WHERE p.rootid <> '' AND p.deleteat = 0 AND t.postid IS NULL
GROUP BY p.rootid
