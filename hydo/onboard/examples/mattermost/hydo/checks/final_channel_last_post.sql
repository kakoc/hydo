-- hydo-msg: each channel's LastPostAt is at least the creation time of its newest post (the sidebar orders channels by it, and clients fetch what changed since it)
SELECT c.name, c.lastpostat, max(p.createat)
FROM channels c JOIN posts p ON p.channelid = c.id
WHERE c.name IN ('c0', 'c1', 'c2')
GROUP BY c.name, c.lastpostat
HAVING c.lastpostat < max(p.createat)
