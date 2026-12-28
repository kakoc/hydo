# An online store under hydo

EverShop (github.com/evershopcommerce/evershop) is an e-commerce platform in Node.js with
PostgreSQL. A product can manage its stock: a cart with more items than the stock gets an error
from the store. This example runs the store and its database in one guest. The
promise under test: the store accepts no more orders of a product than it has in stock.

## The short answers

- **What was found?** Checkouts at the same moment sell more than the stock. The first run
  without faults accepts 12 orders for a product with 10 in stock. On Docker without hydo, 20
  checkouts at once for 5 in stock give 20 orders and a stock of -15.
- **Is it a bug?** Yes. One checkout after another stops at the stock, and the store refuses the
  others with the error `Order validation failed: Cart has errors`.
- **Where does the folder come from?** Bug campaign AA wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client and the checks of `hydo/tail.yaml`.

## The version

The branch `dev` (the default branch) at commit `935c5b568c7a`. `hydo compose` builds the app's
image from the repository's `Dockerfile` (`build:` in the Compose file). The release 2.4.0 has the
same stock code. In 2.4.0, most checkouts at the same moment fail first with 500
`duplicate key value violates unique constraint "ORDER_NUMBER_UNIQUE"`, which PR #1241 fixed on
`dev`.

## The workload and the checks

- `first_evc_init` creates the administrator with EverShop's own command
  (`evershop.js user:create`, through `hydo-oci app`). Then it creates the product `LIM`: 10 in
  stock, stock management on, price 0, no shipping.
- `parallel_driver_buy` makes 4 guest carts with one `LIM` each, then sends the 4 checkouts at
  once (`POST /api/carts/<cart>/checkout`, payment method `zero_checkout`).
- `checks/final_stock` (`evc check`) fails when the store acknowledged more orders than the stock.
- `serial/hydo/` is the same setup with one checkout at a time, as the contrast.

The price 0 and no shipping keep a guest checkout to an email address. The stock check is the
same for every order.

## How to run it

Run these commands in a clone of EverShop at commit `935c5b568c7a`, with hydo 0.15.1 and Docker:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/evershop/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=1 | run"
```

For the contrast, run `cp -r serial/hydo/. hydo/` before `hydo build`.

## The runs

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| schedule | vCPUs | verdict | fingerprint |
|---|---|---|---|
| `disk=none dseed=1 \| run` | 1 | VIOLATION: 12 orders for 10 in stock | `a509a5f37de21e31` (twice) |
| `disk=none dseed=1 \| run` | 4 | VIOLATION: 12 orders for 10 in stock | `c549fede8749d6fb` (twice) |
| `disk=none dseed=2 \| run` | 1 | VIOLATION: 12 orders for 10 in stock | `c43a32b093f0e370` (twice) |
| `disk=none dseed=2 \| run` | 4 | VIOLATION: 12 orders for 10 in stock | `4ca6c97d6a67aec2` (twice) |
| `serial/`: `disk=none dseed=1 \| run` | 1 | OK | `51d165f77f4f60fc` (twice) |
| `serial/`: `disk=none dseed=2 \| run` | 1 | OK | `52ecd44aa72a3281` (twice) |
| `disk=none dseed=0 \| run K=app@5+2` | 1 | VIOLATION: 12 orders for 10 in stock | `e3121ea024022dba` (twice) |
| `disk=cut dseed=0 \| run C=6` | 1 | VIOLATION: 12 orders for 10 in stock | `81fcc7fc6e4088ba` (twice) |
| `disk=none dseed=0 \| run P=database@4+3` | 1 | VIOLATION: 12 orders for 10 in stock | `57f83bab6b16b64a` (twice) |

The run without faults fails, so the campaign ran no exploration of random schedules.

## The cause

1. `checkout` (`checkout/services/checkout.ts`, line 16) loads the cart with `getCartByUUID`. The
   cart item's `qty` resolver (`checkout/services/cart/registerCartItemBaseFields.js`, lines 302 to
   307) reads the product's stock without a lock.
2. `createOrderFunc` (`checkout/services/orderCreator.ts`, lines 196 to 205) validates that cart
   inside the order's transaction. A concurrent checkout's order is not part of the stock it read.
3. The trigger `reduce_product_stock_when_order_placed` (`checkout/migration/Version-1.0.13.ts`,
   line 39) runs `UPDATE product_inventory SET qty = qty - NEW.qty` with no check of the stock.

## Without hydo

`native/main.sh` builds the image from commit `935c5b568c7a` and runs `native/probe.sh`. The probe
starts the Compose setup, creates the product with 5 in stock, and checks out guest carts. On a
GitHub `ubuntu-24.04` runner:

```text
one buyer after another: 5 accepted, carts 6 to 8 refused "This item is out of stock", stock 0
20 carts, checked out one after the other: 5 accepted, 15 "Order validation failed: Cart has errors"
20 carts, checked out at once: 20 accepted, stock -15
```

The cart answer's `cartId` has no dashes, and the checkout wants the dashed id (issue #1218); the
client adds them. The checkout's rate limit answers 429 after about 40 checkouts from one address
in a minute.
