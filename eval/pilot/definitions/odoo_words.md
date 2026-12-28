## 3. Words and names

**Words**

- "Goods" are products that are not services: `product_template.type <> 'service'`. "Products" without more are both.
- The name of an account, such as Postage and Delivery or Cost of Goods Sold, means that one account
  (`account_account.name->>'en_US'`), not all accounts of its type.
- Transfers between the distribution center and the showroom go by way of `Inter-warehouse transit`. What was sent left `SPK/Stock` or
  `SHOW/Stock` for that location; what arrived came out of it. No move goes straight from one to the other.

**Names to show**

- A product by `product_template.name->>'en_US'`, not its code.
- A product category by `product_category.name`, not `complete_name`.
- A customer, shop or supplier by the name of the company (`commercial_partner_id`), not of the contact person.
