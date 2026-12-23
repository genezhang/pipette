"""Run in `odoo shell` right after `base` is installed: the company exists before the accounting app is,
so that Odoo loads the chart of accounts for the right country and currency."""
usd = env.ref("base.USD")
usd.active = True
env.ref("base.main_company").write({
    "name": "Tamarack Trail Supply Co.",
    "street": "410 Greg Street", "city": "Sparks", "zip": "89431",
    "state_id": env.ref("base.state_us_23").id if env.ref("base.state_us_23").code == "NV"
    else env["res.country.state"].search([("code", "=", "NV"), ("country_id.code", "=", "US")]).id,
    "country_id": env.ref("base.us").id,
    "currency_id": usd.id, "phone": "+1 775 555 0140", "email": "office@tamarack-trail.example",
})
env.cr.commit()
print("company:", env.company.name, env.company.country_id.code, env.company.currency_id.name)
