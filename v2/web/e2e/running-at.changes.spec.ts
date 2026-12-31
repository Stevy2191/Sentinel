import { sql } from './seed'
import { expect, test } from './test'

// Three servers of HQ that run at the annex, as `connections::whereabouts` and
// `moved` write it: no switch is read in the demo.
const MOVED = `
  INSERT INTO hosts (folder_id, name, address, kind) SELECT f.id, 'moved-sw-01', '10.20.96.1', 'network' FROM folders f WHERE f.name = 'Annex';
  INSERT INTO interfaces (host_id, key, name, if_index, kind, admin_status, oper_status)
  SELECT id, 'Gi1/0/14', 'Gi1/0/14', 14, 'physical', 'up', 'up' FROM hosts WHERE name = 'moved-sw-01';
  INSERT INTO hosts (folder_id, name, address)
  SELECT f.id, 'moved-srv-0' || n, ('10.20.97.' || n)::inet FROM folders f, generate_series(1, 3) n WHERE f.name = 'HQ';
  INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
  SELECT id, '', 'UP', 'hard', 'OK: 5 of 5 replies.', now(), '{}' FROM hosts WHERE name LIKE 'moved-srv-%' ON CONFLICT DO NOTHING;
  INSERT INTO host_stays (host_id, site_id, switch_id, port_id, since, seen, until, away)
  SELECT h.id, f.id, i.host_id, i.id, now() - v.since::interval, now() - v.seen::interval, now() - v.until::interval, v.site = 'Annex'
  FROM hosts h CROSS JOIN (VALUES ('HQ', '90 days', '26 minutes', '26 minutes'), ('Annex', '26 minutes', '2 minutes', NULL)) v (site, since, seen, until)
  JOIN folders f ON f.name = v.site JOIN interfaces i ON i.name = 'Gi1/0/14' AND i.host_id = (SELECT id FROM hosts WHERE name = 'moved-sw-01')
  WHERE h.name LIKE 'moved-srv-%';
  INSERT INTO services (host_id, name, kind, params)
  SELECT id, 'Running at Annex', 'moved', '{}' FROM hosts WHERE name = 'moved-srv-01';
  INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, times_fired)
  SELECT id, 'Running at Annex', 'high', '3 servers of HQ are running at Annex.', now() - interval '15 minutes', now(), 1 FROM hosts WHERE name = 'moved-srv-01';
  INSERT INTO moved_problems (problem_id, home_id, site_id)
  SELECT p.id, (SELECT id FROM folders WHERE name = 'HQ'), (SELECT id FROM folders WHERE name = 'Annex') FROM problems p WHERE p.service = 'Running at Annex';
  INSERT INTO moved_hosts (problem_id, host_id, switch_id, port_id, since)
  SELECT p.problem_id, s.host_id, s.switch_id, s.port_id, s.since FROM moved_problems p, host_stays s WHERE s.away;
  INSERT INTO problem_events (problem_id, kind, text, detail) SELECT id, 'moved', '', '{"host": "moved-srv-03"}' FROM problems WHERE service = 'Running at Annex';`

test('servers that run at another site', async ({ page }) => {
  sql(MOVED)
  try {
    const shot = (name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)
    await page.goto('/hosts')
    await page.getByRole('button', { name: 'Filters' }).click()
    await page.getByLabel('Running at').selectOption({ label: 'another site than its own' })
    await expect(page).toHaveURL(/away=true/)
    await page.keyboard.press('Escape')
    const rows = page.getByRole('table', { name: 'Hosts' }).locator('tbody tr')
    await expect(rows).toHaveCount(3)
    await expect(rows.first()).toContainText('Running at Annex')
    await shot('hosts')

    await page.getByRole('link', { name: 'moved-srv-02', exact: true }).click()
    await expect(page.getByRole('link', { name: 'Running at Annex' })).toBeVisible()
    const card = page.getByRole('region', { name: 'Where it runs' })
    await expect(card).toContainText('UsuallyHQ')
    await expect(card.getByRole('link', { name: 'Gi1/0/14' })).toBeVisible()
    await expect(card.getByRole('listitem')).toHaveCount(1)
    await expect(card.getByRole('listitem')).toContainText('HQ')
    await shot('host')

    await page.goto('/problems?q=Running')
    await page.getByRole('link', { name: '3 servers of HQ are running at Annex' }).click()
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('3 servers of HQ are running at Annex')
    await expect(page.getByRole('region', { name: 'What happened' })).toContainText('Switches at Annex have them on their ports')
    await expect(page.getByRole('table', { name: 'Servers that moved' }).locator('tbody tr')).toHaveCount(3)
    await expect(page.getByText('moved-srv-03 moved there too')).toBeVisible()
    await shot('problem')

    // One that never moved has no such card.
    await page.goto('/hosts?q=dc01')
    await page.getByRole('link', { name: 'dc01', exact: true }).first().click()
    await expect(page.getByRole('region', { name: 'About' })).toBeVisible()
    await expect(page.getByRole('region', { name: 'Where it runs' })).toHaveCount(0)
  } finally {
    sql(`DELETE FROM hosts WHERE name LIKE 'moved-s%';`)
  }
})
