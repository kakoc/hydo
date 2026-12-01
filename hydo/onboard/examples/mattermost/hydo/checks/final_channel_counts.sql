-- hydo-msg: each channel's message counts equal its posts: a member's unread count is the channel's TotalMsgCount minus the count the member has read, so a count that misses a post hides it from the unread badge
SELECT c.name, c.totalmsgcount, n.posts, c.totalmsgcountroot, n.roots
FROM channels c
JOIN (SELECT channelid, count(*) AS posts, count(*) FILTER (WHERE rootid = '') AS roots
      FROM posts
      WHERE type NOT IN ('system_join_leave', 'system_add_remove', 'system_join_channel', 'system_leave_channel',
                         'system_join_team', 'system_leave_team', 'system_add_to_channel', 'system_remove_from_channel',
                         'system_add_to_team', 'system_remove_from_team')
      GROUP BY channelid) n ON n.channelid = c.id
WHERE c.name IN ('c0', 'c1', 'c2') AND (c.totalmsgcount <> n.posts OR c.totalmsgcountroot <> n.roots)
