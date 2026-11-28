// The pages of the variants `users` and `users-fixed` (Milestone 396): the shop for the walk's
// two browsers and its reload check. `users` has three planted bugs, each fixed in `users-fixed`:
//
// - a product being added shows "In cart" at once, and a refused add leaves it so, while the
//   cart does not hold it: a fresh load of the page shows "Add to cart" (the reload check);
// - the order page shows any order by its id, also one that another browser placed (the second
//   browser's check that it sees no object of the first one); fixed, it shows only the orders
//   that this browser placed;
// - the delivery date of an order is sent as midnight UTC of the chosen day, so a browser west of
//   UTC asks for the day before (the check of the twin in another time zone); fixed, midnight of
//   the browser's own zone.
import { useEffect, useState } from 'react';
import * as api from './api.js';
import { fmt, newCart, Spinner } from './App.jsx';

export function Products({ cart, setCart, toast }) {
  const [products, setProducts] = useState(null);
  const [adding, setAdding] = useState([]);
  useEffect(() => {
    api.getProducts().then(setProducts, (e) => {
      toast(`We could not load the products (${e.message}).`);
      setProducts([]);
    });
  }, [toast]);
  async function add(p) {
    setAdding((a) => [...a, p.id]);
    try {
      await api.addItem(p.id);
      setCart((c) => ({ ...c, items: [...c.items, p] }));
    } catch (e) {
      toast(`${p.name} was not added to your cart (${e.message}).`);
      // the planted bug: a refused product keeps its "In cart"
      if (!api.PLANTED) setAdding((a) => a.filter((x) => x !== p.id));
    }
  }
  if (!products) return <Spinner>Loading products…</Spinner>;
  return (
    <ul className="products">
      {products.map((p) => (
        <li key={p.id}>
          <span data-testid="product-name">{p.name}</span> <span>{fmt(p.price)}</span>{' '}
          <button aria-label={`Add ${p.name} to cart`} onClick={() => add(p)}>
            {adding.includes(p.id) || cart.items.some((x) => x.id === p.id) ? 'In cart' : 'Add to cart'}
          </button>
        </li>
      ))}
    </ul>
  );
}

// the planted bug: the date field's day read as midnight UTC; fixed: midnight of this browser
const deliverOn = (day) => new Date(api.PLANTED ? day : `${day}T00:00`).toISOString();

export function Checkout({ cart, setCart, go, toast }) {
  const [busy, setBusy] = useState(false);
  const total = cart.items.reduce((s, p) => s + p.price, 0);
  async function place() {
    setBusy(true);
    try {
      const body = { cart: cart.id, count: cart.items.length, total };
      if (cart.deliverOn) body.deliver_on = deliverOn(cart.deliverOn);
      const order = await api.call('/api/orders', api.post(body, { 'Idempotency-Key': `order-${cart.id}` }));
      localStorage.setItem('orders', `${localStorage.getItem('orders') || ''} ${order.id}`);
      setCart(newCart());
      go(`/orders/${order.id}`);
    } catch (e) {
      toast(`Your order was not placed (${e.message}). Please try again.`);
      setBusy(false);
    }
  }
  return (
    <section>
      <h1>Checkout</h1>
      <ul>
        {cart.items.map((p, i) => (
          <li key={i}>
            {p.name} {fmt(p.price)}
          </li>
        ))}
      </ul>
      <p data-testid="total">Total {fmt(total)}</p>
      <label>
        Delivery date{' '}
        <input type="date" value={cart.deliverOn || ''} onChange={(e) => setCart((c) => ({ ...c, deliverOn: e.target.value }))} />
      </label>
      <button onClick={place} disabled={busy || cart.items.length === 0}>
        Place order
      </button>
      {busy && <Spinner>Placing your order…</Spinner>}
    </section>
  );
}

export function Order({ id, toast }) {
  const [order, setOrder] = useState(null);
  const [failed, setFailed] = useState(false);
  // the planted bug: any order by its id; fixed: only the orders that this browser placed
  const mine = api.PLANTED || (localStorage.getItem('orders') || '').split(' ').includes(id);
  useEffect(() => {
    if (!mine) return;
    api.getOrder(id).then(setOrder, (e) => {
      setFailed(true);
      toast(`We could not load order ${id} (${e.message}).`);
    });
  }, [id, toast, mine]);
  if (!mine) return <p>Order {id} was not found.</p>;
  if (failed) return <p>Order {id} could not be loaded.</p>;
  if (!order) return <Spinner>Loading your order…</Spinner>;
  return (
    <section>
      <h1 data-testid="order-title">Order {order.id} confirmed</h1>
      <p>Total {fmt(order.total)}</p>
      {order.deliver_on && <p>Delivery on {new Date(order.deliver_on).toLocaleDateString()}</p>}
    </section>
  );
}

// the page of a path, as App's
export function page(path, { cart, setCart, go, toast }) {
  if (path === '/checkout') return <Checkout cart={cart} setCart={setCart} go={go} toast={toast} />;
  if (path.startsWith('/orders/')) return <Order id={path.slice(8)} toast={toast} />;
  return <Products cart={cart} setCart={setCart} toast={toast} />;
}
