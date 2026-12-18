package shop.core;

import java.util.ArrayList;
import java.util.List;
import java.util.stream.Collectors;

public class OrderServiceImpl implements OrderService {

    private final List<Order> orders = new ArrayList<>();

    @Override
    public Order create(String customer) {
        Order order = new Order(orders.size() + 1);
        orders.add(order);
        return order;
    }

    @Override
    public void pay(Order order) {
        order.pay();
    }

    @Override
    public List<Order> findByState(Order.State state) {
        return orders.stream().filter(order -> order.getState() == state).collect(Collectors.toList());
    }
}
