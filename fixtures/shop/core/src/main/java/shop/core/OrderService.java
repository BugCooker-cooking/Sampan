package shop.core;

import java.util.List;

public interface OrderService {

    Order create(String customer);

    /** Marks an order as paid. */
    void pay(Order order);

    List<Order> findByState(Order.State state);
}
